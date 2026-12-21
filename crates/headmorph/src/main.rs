//! HeadMorph application entry point.

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use headmorph::SAMPLE_RATE_HZ;
use headmorph::config::AppConfig;
use headmorph::devices::{
    audio_host, enumerate_devices, format_stream_config, physical_outputs, resolve_physical_output,
};
use headmorph::engine::Engine;
use headmorph::error::{AppError, AppResult};
use headmorph::models::{model_names, resolve_profile};
use headmorph::state::AppState;
use headmorph::virtual_nodes::VirtualNodes;

#[cfg(target_os = "windows")]
fn relaunch_with_bundled_runtime() -> Option<ExitCode> {
    if env::var_os("HEADMORPH_RUNTIME_READY").is_some() {
        return None;
    }
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let share = dir.join("share");
    if !share.is_dir() {
        return None;
    }
    let schemas = share.join("glib-2.0").join("schemas");
    let loaders = dir
        .join("lib")
        .join("gdk-pixbuf-2.0")
        .join("2.10.0")
        .join("loaders.cache");
    let gio_modules = dir.join("lib").join("gio").join("modules");
    let mut command = std::process::Command::new(&exe);
    command
        .args(env::args_os().skip(1))
        .env("HEADMORPH_RUNTIME_READY", "1")
        .env("GTK_DATA_PREFIX", &dir)
        .env("XDG_DATA_DIRS", &share)
        .env("GSETTINGS_SCHEMA_DIR", &schemas);
    if loaders.is_file() {
        command.env("GDK_PIXBUF_MODULE_FILE", &loaders);
    }
    if gio_modules.is_dir() {
        command.env("GIO_EXTRA_MODULES", &gio_modules);
    }
    let status = command.status().ok()?;
    Some(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn main() -> ExitCode {
    #[cfg(target_os = "windows")]
    if let Some(code) = relaunch_with_bundled_runtime() {
        return code;
    }
    let args: Vec<String> = env::args().skip(1).collect();
    match run_cli(&args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "headmorph {}\n\nUsage:\n  headmorph [--config <path>] outputs\n  headmorph [--config <path>] models\n  headmorph [--config <path>] set-output <substring>\n  headmorph [--config <path>] set-source <model>\n  headmorph [--config <path>] set-target <model>\n  headmorph [--config <path>] set-profile <profile.toml>\n  headmorph [--config <path>] set-measurements-dir <directory>\n  headmorph [--config <path>] show-config\n  headmorph [--config <path>] run\n  headmorph [--config <path>] tray\n  headmorph --help | --version\n\nDefault config path: $XDG_CONFIG_HOME/headmorph/config.toml, $HOME/.config/headmorph/config.toml, or %APPDATA%\\headmorph\\config.toml on Windows.\n`outputs` lists selectable physical outputs; `models` lists CSV curves in the\nmeasurement library; `set-source`/`set-target` choose the headphone pair.\n`set-profile` sets the pair from a generated profile's model names.",
        env!("CARGO_PKG_VERSION")
    );
}

fn split_config_arg(args: &[String]) -> AppResult<(PathBuf, Vec<String>)> {
    let mut config_path = AppConfig::default_path()?;
    let mut remaining = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--config" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| AppError::new("--config needs a path"))?;
            config_path = PathBuf::from(value);
            index += 2;
        } else {
            remaining.push(args[index].clone());
            index += 1;
        }
    }
    Ok((config_path, remaining))
}

fn run_cli(args: &[String]) -> AppResult<ExitCode> {
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return Ok(ExitCode::SUCCESS);
    }
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("headmorph {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let (config_path, command_args) = split_config_arg(args)?;
    let Some(command) = command_args.first().map(String::as_str) else {
        print_help();
        return Ok(ExitCode::SUCCESS);
    };
    let rest = &command_args[1..];
    match command {
        "outputs" => {
            command_outputs()?;
            Ok(ExitCode::SUCCESS)
        }
        "set-output" => {
            let query = rest
                .first()
                .ok_or_else(|| AppError::new("set-output needs a device substring"))?;
            command_set_output(&config_path, query)?;
            Ok(ExitCode::SUCCESS)
        }
        "models" => {
            command_models(&config_path)?;
            Ok(ExitCode::SUCCESS)
        }
        "set-source" => {
            let model = rest
                .first()
                .ok_or_else(|| AppError::new("set-source needs a model name"))?;
            command_set_model(&config_path, model, true)?;
            Ok(ExitCode::SUCCESS)
        }
        "set-target" => {
            let model = rest
                .first()
                .ok_or_else(|| AppError::new("set-target needs a model name"))?;
            command_set_model(&config_path, model, false)?;
            Ok(ExitCode::SUCCESS)
        }
        "set-measurements-dir" => {
            let directory = rest
                .first()
                .ok_or_else(|| AppError::new("set-measurements-dir needs a directory"))?;
            command_set_measurements_dir(&config_path, directory)?;
            Ok(ExitCode::SUCCESS)
        }
        "set-profile" => {
            let path = rest
                .first()
                .ok_or_else(|| AppError::new("set-profile needs a profile path"))?;
            command_set_profile(&config_path, path)?;
            Ok(ExitCode::SUCCESS)
        }
        "show-config" => {
            command_show_config(&config_path)?;
            Ok(ExitCode::SUCCESS)
        }
        "run" => command_run(&config_path),
        "tray" => {
            headmorph::tray::run_tray(config_path)?;
            Ok(ExitCode::SUCCESS)
        }
        other => Err(AppError::new(format!(
            "unknown command '{other}' (try --help)"
        ))),
    }
}

fn command_outputs() -> AppResult<()> {
    let virtual_nodes = VirtualNodes::create()?;
    let nodes = virtual_nodes.collect_nodes()?;
    let host = audio_host()?;
    let entries = enumerate_devices(&host, &nodes)?;
    let outputs = physical_outputs(&entries);
    if outputs.is_empty() {
        println!("no physical outputs found");
        return Ok(());
    }
    println!("physical outputs ({}):", outputs.len());
    for (index, entry) in outputs.iter().enumerate() {
        println!(
            "  [{index}] {} | {} | default_out=({})",
            entry.description,
            entry.id,
            format_stream_config(entry.default_output.as_ref())
        );
    }
    Ok(())
}

fn command_set_output(config_path: &Path, query: &str) -> AppResult<()> {
    let virtual_nodes = VirtualNodes::create()?;
    let nodes = virtual_nodes.collect_nodes()?;
    let host = audio_host()?;
    let entries = enumerate_devices(&host, &nodes)?;
    let entry = resolve_physical_output(&entries, query)?;
    let mut config = AppConfig::load_or_default(config_path)?;
    config.output = entry.id.clone();
    config.save(config_path)?;
    println!("output = {} ({})", entry.id, entry.description);
    if config.profile.trim().is_empty() {
        println!("profile is not set; run: headmorph set-profile <profile.toml>");
    }
    Ok(())
}

fn command_models(config_path: &Path) -> AppResult<()> {
    let config = AppConfig::load_or_default(config_path)?;
    let (dir, names) = model_names(&config)?;
    println!("measurement library: {}", dir.display());
    if names.is_empty() {
        println!("no models found (add CSV curves to the directory)");
    } else {
        for name in names {
            println!("  {name}");
        }
    }
    Ok(())
}

fn command_set_model(config_path: &Path, model: &str, source: bool) -> AppResult<()> {
    let mut config = AppConfig::load_or_default(config_path)?;
    let (dir, names) = model_names(&config)?;
    if !names.iter().any(|name| name == model) {
        let available = if names.is_empty() {
            "(none)".to_string()
        } else {
            names.join(", ")
        };
        return Err(AppError::new(format!(
            "model '{model}' not found in {}; available: {available}",
            dir.display()
        )));
    }
    let other = if source {
        config.target_model.as_str()
    } else {
        config.source_model.as_str()
    };
    if other == model {
        return Err(AppError::new(format!(
            "source and target models must differ: '{model}'"
        )));
    }
    headmorph::catalog::ensure_downloaded(&config, model)?;
    if source {
        config.source_model = model.to_string();
    } else {
        config.target_model = model.to_string();
    }
    config.save(config_path)?;
    println!(
        "{} = {model}",
        if source {
            "source_model"
        } else {
            "target_model"
        }
    );
    Ok(())
}

fn command_set_measurements_dir(config_path: &Path, directory: &str) -> AppResult<()> {
    let canonical = std::fs::canonicalize(directory).map_err(|error| {
        AppError::new(format!(
            "failed to resolve measurements dir {directory}: {error}"
        ))
    })?;
    let mut config = AppConfig::load_or_default(config_path)?;
    config.measurements_dir = canonical.to_string_lossy().into_owned();
    config.save(config_path)?;
    println!("measurements_dir = {}", config.measurements_dir);
    Ok(())
}

fn command_set_profile(config_path: &Path, profile_path: &str) -> AppResult<()> {
    let canonical = std::fs::canonicalize(profile_path).map_err(|error| {
        AppError::new(format!("failed to resolve profile {profile_path}: {error}"))
    })?;
    let text = std::fs::read_to_string(&canonical).map_err(|error| {
        AppError::new(format!(
            "failed to read profile {}: {error}",
            canonical.display()
        ))
    })?;
    let profile = profile::Profile::from_toml_str(&text).map_err(|error| {
        AppError::new(format!("invalid profile {}: {error}", canonical.display()))
    })?;
    if profile.sample_rate_hz != SAMPLE_RATE_HZ {
        return Err(AppError::new(format!(
            "profile sample rate {} Hz is not {SAMPLE_RATE_HZ} Hz",
            profile.sample_rate_hz
        )));
    }
    let mut config = AppConfig::load_or_default(config_path)?;
    let (dir, names) = model_names(&config)?;
    for model in [&profile.source_model, &profile.target_model] {
        if !names.iter().any(|name| name == model) {
            eprintln!(
                "warning: model '{model}' is not in measurement library {}",
                dir.display()
            );
        }
    }
    config.source_model = profile.source_model;
    config.target_model = profile.target_model;
    config.save(config_path)?;
    println!("source_model = {}", config.source_model);
    println!("target_model = {}", config.target_model);
    Ok(())
}

fn command_show_config(config_path: &Path) -> AppResult<()> {
    let config = AppConfig::load_or_default(config_path)?;
    println!("# {}", config_path.display());
    print!("{}", config.to_toml_string()?);
    Ok(())
}

fn report_failure(engine: &mut Engine, reason: &str) -> ExitCode {
    engine.stop_with_error(reason);
    eprintln!("warning: {reason}; playback stopped (no automatic output switch)");
    if let AppState::Error(message) = engine.state() {
        eprintln!("state: error ({message})");
    }
    ExitCode::from(1)
}

fn command_run(config_path: &Path) -> AppResult<ExitCode> {
    let config = AppConfig::load_or_default(config_path)?;
    config.validate_for_run()?;
    let profile = resolve_profile(&config)?;
    let mut engine = Engine::new(&config)?;
    engine.start(&config, &profile)?;
    println!(
        "HeadMorph running: capture from virtual source, output to \"{}\" ({})",
        engine.output_description(),
        engine.output_id()
    );
    println!(
        "filter latency: {} samples; press Ctrl-C to stop",
        engine.latency_samples()
    );
    let mut last_status = Instant::now();
    let mut last_output_check = Instant::now();
    let terminate = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, terminate.clone());
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, terminate.clone());
    loop {
        if terminate.load(std::sync::atomic::Ordering::Relaxed) {
            engine.stop();
            return Ok(ExitCode::SUCCESS);
        }
        engine.pump(Duration::from_millis(50));
        if last_output_check.elapsed() >= Duration::from_millis(250) {
            last_output_check = Instant::now();
            if let Some(reason) = engine.check_output() {
                return Ok(report_failure(&mut engine, &reason));
            }
        }
        if let Some(reason) = engine.failure() {
            return Ok(report_failure(&mut engine, &reason));
        }
        if last_status.elapsed() >= Duration::from_secs(5) {
            let stats = engine.stats();
            println!(
                "running: input_frames={} output_frames={} underruns={} dropped={} xruns={}",
                stats.input_frames,
                stats.output_frames,
                stats.underruns,
                stats.dropped_samples,
                stats.xruns
            );
            last_status = Instant::now();
        }
    }
}

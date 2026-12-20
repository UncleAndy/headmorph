//! Stage 5 tray GUI: Start/Stop, output/model selection, state icon and notifications.

use std::path::PathBuf;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::AppConfig;
use crate::engine::Engine;
use crate::error::{AppError, AppResult};
use crate::models::{model_names, resolve_profile};
use crate::state::AppState;

const MENU_ID_START_STOP: &str = "start-stop";
const MENU_ID_VOLUME: &str = "volume-window";
const MENU_ID_QUIT: &str = "quit";

struct TrayApp {
    config_path: PathBuf,
    config: AppConfig,
    engine: Engine,
    tray: TrayIcon,
    menu_key: String,
    last_output_check: Instant,
    last_menu_refresh: Instant,
    last_stats: Instant,
    last_resume_check: Instant,
    pending_resume: Option<bool>,
    volume_window: Option<Child>,
}

/// Runs the tray application until the user chooses Quit.
pub fn run_tray(config_path: PathBuf) -> AppResult<()> {
    let config = AppConfig::load_or_default(&config_path)?;
    let engine = Engine::new(&config)?;
    let tray = TrayIconBuilder::new()
        .with_tooltip(tooltip_for(engine.state()))
        .with_icon(state_icon(engine.state()))
        .build()
        .map_err(|error| AppError::new(format!("failed to create tray icon: {error}")))?;
    let mut app = TrayApp {
        config_path,
        config,
        engine,
        tray,
        menu_key: String::new(),
        last_output_check: Instant::now(),
        last_menu_refresh: Instant::now(),
        last_stats: Instant::now(),
        last_resume_check: Instant::now(),
        pending_resume: None,
        volume_window: None,
    };
    app.refresh()?;

    let receiver = MenuEvent::receiver();
    let terminate = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, terminate.clone());
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, terminate.clone());
    loop {
        if terminate.load(Ordering::Relaxed) {
            app.close_volume_window();
            app.engine.restore_output_volume()?;
            return Ok(());
        }
        app.engine.pump(Duration::from_millis(20));
        while let Ok(event) = receiver.try_recv() {
            if app.handle_menu_event(event.id.0.as_str())? {
                return Ok(());
            }
        }
        if app.engine.is_streaming() {
            if app.last_output_check.elapsed() >= Duration::from_millis(250) {
                app.last_output_check = Instant::now();
                if let Some(reason) = app.engine.check_output() {
                    app.fail(&reason, true)?;
                } else if let Some(reason) = app.engine.failure() {
                    app.fail(&reason, false)?;
                }
            }
            if matches!(app.engine.state(), AppState::Running)
                && app.last_stats.elapsed() >= Duration::from_secs(5)
            {
                app.last_stats = Instant::now();
                let stats = app.engine.stats();
                println!(
                    "running: input_frames={} output_frames={} underruns={} dropped={} xruns={}",
                    stats.input_frames,
                    stats.output_frames,
                    stats.underruns,
                    stats.dropped_samples,
                    stats.xruns
                );
            }
        }
        if app.pending_resume.is_some()
            && app.last_resume_check.elapsed() >= Duration::from_millis(500)
        {
            app.last_resume_check = Instant::now();
            app.try_resume()?;
        }
        if app.last_menu_refresh.elapsed() >= Duration::from_secs(2) {
            app.last_menu_refresh = Instant::now();
            app.refresh()?;
        }
    }
}

impl TrayApp {
    fn refresh(&mut self) -> AppResult<()> {
        let models = model_names(&self.config);
        let outputs = self.engine.available_outputs();
        let key = menu_key(&self.engine, &self.config, &models, &outputs);
        if key != self.menu_key {
            let menu = build_menu(&self.engine, &self.config, &models, &outputs)?;
            self.tray.set_menu(Some(Box::new(menu)));
            self.tray
                .set_icon(Some(state_icon(self.engine.state())))
                .map_err(|error| AppError::new(format!("failed to set tray icon: {error}")))?;
            self.tray
                .set_tooltip(Some(tooltip_for(self.engine.state())))
                .map_err(|error| AppError::new(format!("failed to set tray tooltip: {error}")))?;
            self.menu_key = key;
        }
        Ok(())
    }

    fn handle_menu_event(&mut self, id: &str) -> AppResult<bool> {
        if id == MENU_ID_QUIT {
            self.close_volume_window();
            self.engine.restore_output_volume()?;
            return Ok(true);
        }
        if id == MENU_ID_VOLUME {
            if let Err(error) = self.open_volume_window() {
                notify_error(&format!("Не удалось открыть окно громкости: {error}"));
            }
            return Ok(false);
        }
        if id == MENU_ID_START_STOP {
            self.pending_resume = None;
            if matches!(self.engine.state(), AppState::Running) {
                self.engine.stop();
                self.refresh()?;
            } else {
                self.start_playback()?;
            }
            return Ok(false);
        }
        if let Some(output) = id.strip_prefix("output:") {
            if self.config.output != output {
                self.config.output = output.to_string();
                if let Err(error) = self.engine.remember_output_volume(&self.config) {
                    eprintln!("warning: failed to remember output volume: {error}");
                }
                self.config_changed()?;
            }
            return Ok(false);
        }
        if let Some(model) = id.strip_prefix("source:") {
            if let Err(error) = crate::catalog::ensure_downloaded(&self.config, model) {
                notify_error(&format!("Не удалось загрузить модель '{model}': {error}"));
                return Ok(false);
            }
            self.config.source_model = model.to_string();
            self.config_changed()?;
            return Ok(false);
        }
        if let Some(model) = id.strip_prefix("target:") {
            if let Err(error) = crate::catalog::ensure_downloaded(&self.config, model) {
                notify_error(&format!("Не удалось загрузить модель '{model}': {error}"));
                return Ok(false);
            }
            self.config.target_model = model.to_string();
            self.config_changed()?;
            return Ok(false);
        }
        Ok(false)
    }

    fn config_changed(&mut self) -> AppResult<()> {
        self.pending_resume = None;
        let was_running = matches!(self.engine.state(), AppState::Running);
        if was_running {
            self.engine.stop();
        }
        self.engine.clear_error();
        if let Err(error) = self.config.save(&self.config_path) {
            notify_error(&format!("Не удалось сохранить настройки: {error}"));
        }
        if was_running {
            self.start_playback()?;
        } else if let Err(error) = self.engine.start_passthrough(&self.config) {
            let reason = error.to_string();
            self.engine.record_start_failure(&reason);
            notify_error(&format!(
                "Не удалось запустить звук без коррекции: {reason}"
            ));
        }
        self.refresh()
    }

    fn start_playback(&mut self) -> AppResult<()> {
        self.engine.clear_error();
        let prepared = self
            .config
            .validate_for_run()
            .and_then(|_| resolve_profile(&self.config));
        let result = match prepared {
            Ok(profile) => self.engine.start(&self.config, &profile),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => {
                println!(
                    "HeadMorph correction: {} -> {}; output \"{}\" ({})",
                    self.config.source_model,
                    self.config.target_model,
                    self.engine.output_description(),
                    self.engine.output_id()
                );
                self.refresh()?;
            }
            Err(error) => {
                let reason = error.to_string();
                self.engine.record_start_failure(&reason);
                notify_error(&format!("Не удалось запустить: {reason}"));
                self.refresh()?;
            }
        }
        Ok(())
    }

    fn close_volume_window(&mut self) {
        if let Some(mut child) = self.volume_window.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }

    fn open_volume_window(&mut self) -> AppResult<()> {
        if let Some(child) = self.volume_window.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
            self.volume_window = None;
        }
        let Some(node_id) = self.engine.output_node_id(&self.config.output)? else {
            return Err(AppError::new(format!(
                "selected physical output '{}' is not available",
                self.config.output
            )));
        };
        let description = self
            .engine
            .available_outputs()?
            .into_iter()
            .find(|(id, _)| id == &self.config.output)
            .map(|(_, description)| description)
            .unwrap_or_else(|| self.config.output.clone());
        let executable = std::env::current_exe()
            .map_err(|error| AppError::new(format!("failed to resolve executable: {error}")))?;
        let child = std::process::Command::new(executable)
            .arg("volume-window")
            .arg("--node-id")
            .arg(node_id.to_string())
            .arg("--description")
            .arg(description)
            .spawn()
            .map_err(|error| AppError::new(format!("failed to open volume window: {error}")))?;
        self.volume_window = Some(child);
        Ok(())
    }

    fn fail(&mut self, reason: &str, resumable: bool) -> AppResult<()> {
        let was_running = matches!(self.engine.state(), AppState::Running);
        self.engine.stop_with_error(reason);
        self.pending_resume = if resumable { Some(was_running) } else { None };
        notify_error(reason);
        self.refresh()
    }

    fn try_resume(&mut self) -> AppResult<()> {
        let Some(was_running) = self.pending_resume else {
            return Ok(());
        };
        if !matches!(self.engine.state(), AppState::Error(_))
            || self.config.output.trim().is_empty()
        {
            self.pending_resume = None;
            return Ok(());
        }
        match self.engine.output_available(&self.config.output) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(error) => {
                eprintln!("warning: failed to check output availability: {error}");
                return Ok(());
            }
        }
        self.pending_resume = None;
        self.engine.clear_error();
        if was_running {
            self.start_playback()?;
        } else if let Err(error) = self.engine.start_passthrough(&self.config) {
            let reason = error.to_string();
            self.engine.record_start_failure(&reason);
            notify_error(&format!("Не удалось возобновить звук: {reason}"));
            self.refresh()?;
        }
        if matches!(self.engine.state(), AppState::Error(_)) {
            self.pending_resume = Some(was_running);
        } else {
            println!("HeadMorph: physical output reconnected; playback resumed");
            notify_info("Физический выход снова доступен — звук восстановлен.");
            self.refresh()?;
        }
        Ok(())
    }
}

fn menu_key(
    engine: &Engine,
    config: &AppConfig,
    models: &AppResult<(PathBuf, Vec<String>)>,
    outputs: &AppResult<Vec<(String, String)>>,
) -> String {
    format!(
        "{:?}|{}|{}|{}|{:?}|{:?}",
        engine.state(),
        config.source_model,
        config.target_model,
        config.output,
        models
            .as_ref()
            .map(|(_, names)| names)
            .map_err(|e| e.to_string()),
        outputs.as_ref().map_err(|e| e.to_string()),
    )
}

fn build_menu(
    engine: &Engine,
    config: &AppConfig,
    models: &AppResult<(PathBuf, Vec<String>)>,
    outputs: &AppResult<Vec<(String, String)>>,
) -> AppResult<Menu> {
    let menu = Menu::new();
    let status = match engine.state() {
        AppState::Idle => "Состояние: коррекция остановлена (звук без обработки)".to_string(),
        AppState::Running => "Состояние: коррекция работает".to_string(),
        AppState::Error(message) => format!("Ошибка: {message}"),
    };
    let status_item = MenuItem::with_id("status", status, false, None);
    let start_label = if matches!(engine.state(), AppState::Running) {
        "Остановить"
    } else {
        "Запустить"
    };
    let start_item = MenuItem::with_id(MENU_ID_START_STOP, start_label, true, None);
    menu.append(&status_item)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&start_item)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;

    let output_items = match outputs {
        Ok(list) if !list.is_empty() => list
            .iter()
            .map(|(id, description)| {
                CheckMenuItem::with_id(
                    format!("output:{id}"),
                    description.as_str(),
                    true,
                    *id == config.output,
                    None,
                )
            })
            .collect::<Vec<_>>(),
        Ok(_) => vec![CheckMenuItem::with_id(
            "none-output",
            "нет физических выходов",
            false,
            false,
            None,
        )],
        Err(error) => vec![CheckMenuItem::with_id(
            "none-output",
            format!("ошибка списка выходов: {error}"),
            false,
            false,
            None,
        )],
    };
    let selected_output = outputs.as_ref().ok().and_then(|list| {
        list.iter()
            .find(|(id, _)| id == &config.output)
            .map(|(_, description)| description.as_str())
    });
    let output_title = format!(
        "Выход: {}",
        if config.output.is_empty() {
            "не выбран"
        } else {
            selected_output.unwrap_or("выбранный выход недоступен")
        }
    );
    let output_submenu = Submenu::new(output_title, true);
    for item in &output_items {
        output_submenu
            .append(item)
            .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    }
    menu.append(&output_submenu)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    let volume_item = MenuItem::with_id(MENU_ID_VOLUME, "Громкость выхода…", true, None);
    menu.append(&volume_item)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;

    let source_submenu = model_submenu("Наушники", config.source_model.as_str(), "source", models);
    let target_submenu = model_submenu(
        "Целевой звук",
        config.target_model.as_str(),
        "target",
        models,
    );
    menu.append(&source_submenu)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    menu.append(&target_submenu)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;

    menu.append(&PredefinedMenuItem::separator())
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    let quit_item = MenuItem::with_id(MENU_ID_QUIT, "Выход из приложения", true, None);
    menu.append(&quit_item)
        .map_err(|error| AppError::new(format!("menu error: {error}")))?;
    Ok(menu)
}

fn model_submenu(
    title: &str,
    current: &str,
    prefix: &str,
    models: &AppResult<(PathBuf, Vec<String>)>,
) -> Submenu {
    let label = if current.is_empty() {
        title.to_string()
    } else {
        format!("{title}: {current}")
    };
    let submenu = Submenu::new(label, true);
    let items: Vec<CheckMenuItem> = match models {
        Ok((_, names)) if !names.is_empty() => names
            .iter()
            .map(|name| {
                CheckMenuItem::with_id(
                    format!("{prefix}:{name}"),
                    name.as_str(),
                    true,
                    name == current,
                    None,
                )
            })
            .collect(),
        Ok((dir, _)) => vec![CheckMenuItem::with_id(
            "none-model",
            format!("нет CSV в {}", dir.display()),
            false,
            false,
            None,
        )],
        Err(error) => vec![CheckMenuItem::with_id(
            "none-model",
            format!("ошибка списка моделей: {error}"),
            false,
            false,
            None,
        )],
    };
    for item in &items {
        let _ = submenu.append(item);
    }
    submenu
}

fn tooltip_for(state: &AppState) -> String {
    match state {
        AppState::Idle => "HeadMorph: коррекция остановлена (звук без обработки)".to_string(),
        AppState::Running => "HeadMorph: коррекция работает".to_string(),
        AppState::Error(message) => format!("HeadMorph: ошибка — {message}"),
    }
}

fn state_icon(state: &AppState) -> Icon {
    let (red, green, blue) = match state {
        AppState::Idle => (96, 125, 139),
        AppState::Running => (67, 160, 71),
        AppState::Error(_) => (229, 57, 53),
    };
    let size = 22_u32;
    let center = (size as f32 - 1.0) / 2.0;
    let outer = size as f32 / 2.0 - 1.0;
    let inner = outer - 2.0;
    let mut rgba = vec![0_u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let distance = (dx * dx + dy * dy).sqrt();
            let index = ((y * size + x) * 4) as usize;
            if distance <= outer {
                let (r, g, b) = if distance > inner || distance <= inner / 2.5 {
                    (240, 240, 240)
                } else {
                    (red, green, blue)
                };
                rgba[index] = r;
                rgba[index + 1] = g;
                rgba[index + 2] = b;
                rgba[index + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size, size).expect("generated RGBA icon is valid")
}

fn notify_info(message: &str) {
    if let Err(error) = notify_rust::Notification::new()
        .summary("HeadMorph")
        .body(message)
        .appname("headmorph")
        .show()
    {
        eprintln!("warning: failed to show notification: {error}");
    }
}

fn notify_error(message: &str) {
    if let Err(error) = notify_rust::Notification::new()
        .summary("HeadMorph")
        .body(message)
        .appname("headmorph")
        .show()
    {
        eprintln!("warning: failed to show notification: {error}");
    }
}

impl Drop for TrayApp {
    fn drop(&mut self) {
        self.close_volume_window();
    }
}

//! Offline HeadMorph profile generator and WAV preview tool.

use std::env;
use std::fmt;
use std::fs;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use profile::{
    CorrectionCurve, FIR_TAPS, FilterKind, FirFilter, Licensing, Measurement, Profile, Provenance,
    SAMPLE_RATE_HZ, correction_curve,
};

const TOLERANCE_DB: f64 = 1.0;
const VERIFY_MIN_HZ: f64 = 100.0;
const VERIFY_MAX_HZ: f64 = 10_000.0;
const LOW_VERIFY_MIN_HZ: f64 = 20.0;
const LOW_VERIFY_MAX_HZ: f64 = 100.0;
const DEFAULT_PROVENANCE_SOURCE: &str =
    "oratory1990 via AutoEq (measurements/oratory1990/data/over-ear)";
const DEFAULT_PROVENANCE_RIG: &str =
    "oratory1990 over-ear measurement setup (rig not stated in the AutoEq CSV)";
const DEFAULT_PROVENANCE_DATE: &str =
    "measurement date not stated in AutoEq files; snapshot downloaded 2026-12-20";
const LICENSING_CODE: &str = "MIT";
const LICENSING_DATA_NOTE: &str = "Derived from oratory1990 measurements via AutoEq; keep out of the repository and do not redistribute until the measurement terms are confirmed.";

#[derive(Debug)]
struct CliError(String);

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CliError {}

type CliResult<T> = Result<T, CliError>;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> CliResult<()> {
    match args.first().map(String::as_str) {
        Some("build") => build(&args[1..]),
        Some("apply") => apply(&args[1..]),
        Some("--help" | "-h") | None => {
            print_help();
            Ok(())
        }
        Some("--version" | "-V") => {
            println!("profile-gen {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => Err(CliError::new(format!(
            "unknown command '{other}' (try --help)"
        ))),
    }
}

fn print_help() {
    println!(
        "profile-gen {version}\n\nUsage:\n  profile-gen build --source-csv <CSV> --target-csv <CSV> --out <TOML> [options]\n  profile-gen apply --profile <TOML> --input <WAV> --output <WAV>\n  profile-gen --help | --version\n\nBuild options:\n  --id <ID>                 profile id (default: <source>-to-<target>)\n  --source-model <NAME>     model being corrected (default: source CSV file stem)\n  --target-model <NAME>     target model (default: target CSV file stem)\n  --provenance-source <TEXT>\n  --provenance-rig <TEXT>\n  --provenance-date <TEXT>\n  --taps <2048|4096|8192>   FIR length (default: 2048)\n\nThe filter is a minimum-phase FIR at 48 kHz (2048 taps by default), preamp = -(max gain + 1 dB).\nGeneration fails if the filter magnitude response misses the already smoothed\ntarget by more than 1.0 dB between 100 Hz and 10 kHz.\nThe 20-100 Hz response error is printed as a diagnostic and does not affect acceptance.",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn parse_flag_pairs(args: &[String]) -> CliResult<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let flag = &args[index];
        if !flag.starts_with("--") {
            return Err(CliError::new(format!("unexpected argument '{flag}'")));
        }
        let value = args
            .get(index + 1)
            .ok_or_else(|| CliError::new(format!("missing value for {flag}")))?;
        pairs.push((flag.clone(), value.clone()));
        index += 2;
    }
    Ok(pairs)
}

fn set_once(target: &mut Option<String>, flag: &str, value: String) -> CliResult<()> {
    if target.is_some() {
        return Err(CliError::new(format!("duplicate flag {flag}")));
    }
    *target = Some(value);
    Ok(())
}

fn required_flag(value: Option<String>, flag: &str) -> CliResult<String> {
    value.ok_or_else(|| CliError::new(format!("missing required flag {flag}")))
}

#[derive(Debug, Default)]
struct BuildOptions {
    source_csv: Option<String>,
    target_csv: Option<String>,
    out: Option<String>,
    id: Option<String>,
    source_model: Option<String>,
    target_model: Option<String>,
    provenance_source: Option<String>,
    provenance_rig: Option<String>,
    provenance_date: Option<String>,
    taps: Option<String>,
}

impl BuildOptions {
    fn parse(args: &[String]) -> CliResult<Self> {
        let mut options = Self::default();
        for (flag, value) in parse_flag_pairs(args)? {
            match flag.as_str() {
                "--source-csv" => set_once(&mut options.source_csv, "--source-csv", value)?,
                "--target-csv" => set_once(&mut options.target_csv, "--target-csv", value)?,
                "--out" => set_once(&mut options.out, "--out", value)?,
                "--id" => set_once(&mut options.id, "--id", value)?,
                "--source-model" => {
                    set_once(&mut options.source_model, "--source-model", value)?;
                }
                "--target-model" => {
                    set_once(&mut options.target_model, "--target-model", value)?;
                }
                "--provenance-source" => {
                    set_once(&mut options.provenance_source, "--provenance-source", value)?;
                }
                "--provenance-rig" => {
                    set_once(&mut options.provenance_rig, "--provenance-rig", value)?;
                }
                "--provenance-date" => {
                    set_once(&mut options.provenance_date, "--provenance-date", value)?;
                }
                "--taps" => set_once(&mut options.taps, "--taps", value)?,
                other => {
                    return Err(CliError::new(format!(
                        "unknown option '{other}' for build (try --help)"
                    )));
                }
            }
        }
        Ok(options)
    }
}

#[derive(Debug, Default)]
struct ApplyOptions {
    profile: Option<String>,
    input: Option<String>,
    output: Option<String>,
}

impl ApplyOptions {
    fn parse(args: &[String]) -> CliResult<Self> {
        let mut options = Self::default();
        for (flag, value) in parse_flag_pairs(args)? {
            match flag.as_str() {
                "--profile" => set_once(&mut options.profile, "--profile", value)?,
                "--input" => set_once(&mut options.input, "--input", value)?,
                "--output" => set_once(&mut options.output, "--output", value)?,
                other => {
                    return Err(CliError::new(format!(
                        "unknown option '{other}' for apply (try --help)"
                    )));
                }
            }
        }
        Ok(options)
    }
}

fn build(args: &[String]) -> CliResult<()> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return Ok(());
    }
    let options = BuildOptions::parse(args)?;
    let source_csv = PathBuf::from(required_flag(options.source_csv, "--source-csv")?);
    let target_csv = PathBuf::from(required_flag(options.target_csv, "--target-csv")?);
    let out = PathBuf::from(required_flag(options.out, "--out")?);

    let source_text = read_text(&source_csv)?;
    let target_text = read_text(&target_csv)?;
    let source = Measurement::parse_csv(&source_text)
        .map_err(|error| CliError::new(format!("{}: {error}", source_csv.display())))?;
    let target = Measurement::parse_csv(&target_text)
        .map_err(|error| CliError::new(format!("{}: {error}", target_csv.display())))?;

    let taps = parse_taps(options.taps.as_deref())?;
    let curve = correction_curve(&source, &target);
    let coefficients = dsp_core::design_minimum_phase_fir(
        &curve.frequencies_hz,
        &curve.gain_db,
        SAMPLE_RATE_HZ,
        taps,
    )
    .map_err(|error| CliError::new(format!("FIR synthesis failed: {error}")))?;
    let response_error_db = max_response_error_db(&coefficients, &curve);
    let low_frequency_error_db =
        max_response_error_in_range_db(&coefficients, &curve, LOW_VERIFY_MIN_HZ, LOW_VERIFY_MAX_HZ);
    if response_error_db > TOLERANCE_DB {
        return Err(CliError::new(format!(
            "filter misses target by {response_error_db:.3} dB; tolerance is ±{TOLERANCE_DB:.1} dB between {VERIFY_MIN_HZ:.0} Hz and {VERIFY_MAX_HZ:.0} Hz"
        )));
    }

    let source_model = match options.source_model {
        Some(value) => value,
        None => model_from_path(&source_csv)?,
    };
    let target_model = match options.target_model {
        Some(value) => value,
        None => model_from_path(&target_csv)?,
    };
    let id = options
        .id
        .unwrap_or_else(|| format!("{}-to-{}", slug(&source_model), slug(&target_model)));
    let max_gain_db = curve
        .gain_db
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);

    let profile = Profile {
        id,
        name: format!("{source_model} \u{2192} {target_model}"),
        source_model,
        target_model,
        sample_rate_hz: SAMPLE_RATE_HZ,
        provenance: Provenance {
            source: options
                .provenance_source
                .unwrap_or_else(|| DEFAULT_PROVENANCE_SOURCE.to_string()),
            rig: options
                .provenance_rig
                .unwrap_or_else(|| DEFAULT_PROVENANCE_RIG.to_string()),
            date: options
                .provenance_date
                .unwrap_or_else(|| DEFAULT_PROVENANCE_DATE.to_string()),
        },
        filter: FirFilter {
            kind: FilterKind::MinimumPhaseFir,
            taps,
            preamp_db: curve.preamp_db,
            coefficients,
        },
        licensing: Licensing {
            code: LICENSING_CODE.to_string(),
            data_note: LICENSING_DATA_NOTE.to_string(),
        },
    };
    let toml_text = profile.to_toml_string().map_err(|error| {
        CliError::new(format!("profile validation/serialization failed: {error}"))
    })?;
    write_text(&out, &toml_text)?;

    println!("profile: {}", out.display());
    println!("id: {}", profile.id);
    println!(
        "models: {} -> {}",
        profile.source_model, profile.target_model
    );
    println!(
        "fir: {} taps at {} Hz",
        profile.filter.taps, profile.sample_rate_hz
    );
    println!(
        "max gain: {max_gain_db:.2} dB, preamp: {:.2} dB",
        profile.filter.preamp_db
    );
    println!(
        "max response error: {response_error_db:.3} dB (tolerance +-{TOLERANCE_DB:.1} dB, {VERIFY_MIN_HZ:.0}-{VERIFY_MAX_HZ:.0} Hz)"
    );
    println!(
        "low-frequency response error (diagnostic, {LOW_VERIFY_MIN_HZ:.0}-{LOW_VERIFY_MAX_HZ:.0} Hz): {low_frequency_error_db:.3} dB"
    );
    Ok(())
}

fn parse_taps(raw: Option<&str>) -> CliResult<usize> {
    let taps = match raw {
        Some(value) => value
            .parse::<usize>()
            .map_err(|error| CliError::new(format!("invalid --taps '{value}': {error}")))?,
        None => FIR_TAPS,
    };
    if !profile::is_supported_fir_taps(taps) {
        return Err(CliError::new(format!(
            "--taps must be one of 2048, 4096, 8192 (got {taps})"
        )));
    }
    Ok(taps)
}

fn apply(args: &[String]) -> CliResult<()> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return Ok(());
    }
    let options = ApplyOptions::parse(args)?;
    let profile_path = PathBuf::from(required_flag(options.profile, "--profile")?);
    let input_path = PathBuf::from(required_flag(options.input, "--input")?);
    let output_path = PathBuf::from(required_flag(options.output, "--output")?);

    let profile_text = read_text(&profile_path)?;
    let profile = Profile::from_toml_str(&profile_text)
        .map_err(|error| CliError::new(format!("{}: {error}", profile_path.display())))?;

    let mut reader = WavReader::open(&input_path).map_err(|error| {
        CliError::new(format!("failed to open {}: {error}", input_path.display()))
    })?;
    let spec = reader.spec();
    if spec.sample_rate != profile.sample_rate_hz {
        return Err(CliError::new(format!(
            "{} has sample rate {} Hz but profile requires {} Hz",
            input_path.display(),
            spec.sample_rate,
            profile.sample_rate_hz
        )));
    }
    let channels = usize::from(spec.channels);
    let samples = read_samples(&mut reader, &spec)?;
    let frame_count = samples.len() / channels;
    let preamp_gain = 10.0_f64.powf(profile.filter.preamp_db / 20.0);
    let mut output = vec![0.0_f32; frame_count * channels];
    for channel in 0..channels {
        let channel_samples: Vec<f64> = (0..frame_count)
            .map(|frame| f64::from(samples[frame * channels + channel]))
            .collect();
        let filtered = dsp_core::convolve(&channel_samples, &profile.filter.coefficients);
        for (frame, value) in filtered.iter().take(frame_count).enumerate() {
            output[frame * channels + channel] = (value * preamp_gain) as f32;
        }
    }

    let output_spec = WavSpec {
        channels: spec.channels,
        sample_rate: profile.sample_rate_hz,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| {
            CliError::new(format!("failed to create {}: {error}", parent.display()))
        })?;
    }
    let mut writer = WavWriter::create(&output_path, output_spec).map_err(|error| {
        CliError::new(format!(
            "failed to create {}: {error}",
            output_path.display()
        ))
    })?;
    for &sample in &output {
        writer.write_sample(sample).map_err(|error| {
            CliError::new(format!(
                "failed to write {}: {error}",
                output_path.display()
            ))
        })?;
    }
    writer.finalize().map_err(|error| {
        CliError::new(format!(
            "failed to finalize {}: {error}",
            output_path.display()
        ))
    })?;

    println!("processed: {}", output_path.display());
    println!("input: {}", input_path.display());
    println!(
        "format: {} channel(s), {} Hz, 32-bit float; frames: {frame_count}",
        spec.channels, profile.sample_rate_hz
    );
    println!(
        "fir: {} taps, preamp {:.2} dB",
        profile.filter.taps, profile.filter.preamp_db
    );
    Ok(())
}

fn read_text(path: &Path) -> CliResult<String> {
    fs::read_to_string(path)
        .map_err(|error| CliError::new(format!("failed to read {}: {error}", path.display())))
}

fn write_text(path: &Path, text: &str) -> CliResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| {
            CliError::new(format!("failed to create {}: {error}", parent.display()))
        })?;
    }
    fs::write(path, text)
        .map_err(|error| CliError::new(format!("failed to write {}: {error}", path.display())))
}

fn read_samples<R: Read + Seek>(reader: &mut WavReader<R>, spec: &WavSpec) -> CliResult<Vec<f32>> {
    match spec.sample_format {
        SampleFormat::Float => {
            if spec.bits_per_sample != 32 {
                return Err(CliError::new(format!(
                    "unsupported float WAV bit depth {} (only 32-bit float is supported)",
                    spec.bits_per_sample
                )));
            }
            reader
                .samples::<f32>()
                .map(|sample| {
                    sample.map_err(|error| {
                        CliError::new(format!("failed to read WAV sample: {error}"))
                    })
                })
                .collect::<CliResult<Vec<f32>>>()
        }
        SampleFormat::Int => {
            if spec.bits_per_sample == 0 || spec.bits_per_sample > 32 {
                return Err(CliError::new(format!(
                    "unsupported integer WAV bit depth {}",
                    spec.bits_per_sample
                )));
            }
            let scale = 2.0_f32.powi(i32::from(spec.bits_per_sample) - 1);
            reader
                .samples::<i32>()
                .map(|sample| {
                    let sample = sample.map_err(|error| {
                        CliError::new(format!("failed to read WAV sample: {error}"))
                    })?;
                    Ok(sample as f32 / scale)
                })
                .collect::<CliResult<Vec<f32>>>()
        }
    }
}

fn max_response_error_db(coefficients: &[f64], curve: &CorrectionCurve) -> f64 {
    max_response_error_in_range_db(coefficients, curve, VERIFY_MIN_HZ, VERIFY_MAX_HZ)
}

fn max_response_error_in_range_db(
    coefficients: &[f64],
    curve: &CorrectionCurve,
    min_hz: f64,
    max_hz: f64,
) -> f64 {
    let response = dsp_core::magnitude_response_db(
        coefficients,
        f64::from(SAMPLE_RATE_HZ),
        &curve.frequencies_hz,
    );
    let mut max_error = 0.0_f64;
    for (&frequency_hz, (&measured_db, &target_db)) in curve
        .frequencies_hz
        .iter()
        .zip(response.iter().zip(curve.gain_db.iter()))
    {
        if (min_hz..=max_hz).contains(&frequency_hz) {
            max_error = max_error.max((measured_db - target_db).abs());
        }
    }
    max_error
}

fn model_from_path(path: &Path) -> CliResult<String> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_string)
        .filter(|stem| !stem.trim().is_empty())
        .ok_or_else(|| {
            CliError::new(format!(
                "cannot derive a model name from {}",
                path.display()
            ))
        })
}

fn slug(text: &str) -> String {
    let mut slug = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        "profile".to_string()
    } else {
        slug.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_supported_tap_counts() {
        assert_eq!(parse_taps(None).expect("default"), FIR_TAPS);
        assert_eq!(parse_taps(Some("4096")).expect("4096"), 4_096);
        assert_eq!(parse_taps(Some("8192")).expect("8192"), 8_192);
        assert!(parse_taps(Some("1024")).is_err());
        assert!(parse_taps(Some("abc")).is_err());
    }

    #[test]
    fn slugifies_model_names() {
        assert_eq!(slug("Denon AH-D7200"), "denon-ah-d7200");
        assert_eq!(slug("Beyerdynamic DT 770 Pro"), "beyerdynamic-dt-770-pro");
        assert_eq!(slug("!!!"), "profile");
    }

    #[test]
    fn derives_model_from_file_stem() {
        assert_eq!(
            model_from_path(Path::new("/data/Denon AH-D7200.csv")).expect("stem must exist"),
            "Denon AH-D7200"
        );
        assert!(model_from_path(Path::new("")).is_err());
    }

    #[test]
    fn flat_curve_passes_response_tolerance() {
        let frequencies_hz = profile::log_frequency_grid();
        let gain_db = vec![0.0; frequencies_hz.len()];
        let curve = CorrectionCurve {
            frequencies_hz,
            gain_db,
            preamp_db: profile::preamp_for_gain_db(0.0),
        };
        let coefficients = dsp_core::design_minimum_phase_fir(
            &curve.frequencies_hz,
            &curve.gain_db,
            SAMPLE_RATE_HZ,
            FIR_TAPS,
        )
        .expect("design must succeed");
        let error_db = max_response_error_db(&coefficients, &curve);
        assert!(error_db < 0.01, "flat target error {error_db} dB");
    }

    #[test]
    fn smooth_shelf_passes_response_tolerance() {
        let frequencies_hz = profile::log_frequency_grid();
        let gain_db: Vec<f64> = frequencies_hz
            .iter()
            .map(|&frequency_hz| {
                let x = (frequency_hz / 1_000.0).log2() / 0.5;
                3.0 * (x.tanh() + 1.0)
            })
            .collect();
        let max_gain_db = gain_db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let curve = CorrectionCurve {
            frequencies_hz,
            gain_db,
            preamp_db: profile::preamp_for_gain_db(max_gain_db),
        };
        let coefficients = dsp_core::design_minimum_phase_fir(
            &curve.frequencies_hz,
            &curve.gain_db,
            SAMPLE_RATE_HZ,
            FIR_TAPS,
        )
        .expect("design must succeed");
        let error_db = max_response_error_db(&coefficients, &curve);
        assert!(
            error_db <= TOLERANCE_DB,
            "shelf error {error_db} dB exceeds {TOLERANCE_DB} dB"
        );
    }
}

//! Local measurement library: scans CSV curves and builds correction profiles.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{
    CorrectionCurve, FilterKind, FirFilter, Licensing, Measurement, Profile, ProfileError,
    Provenance, SAMPLE_RATE_HZ, correction_curve,
};

/// Maximum allowed smoothed magnitude response error, in dB.
pub const RESPONSE_TOLERANCE_DB: f64 = 1.0;
/// Lower edge of the response verification band, in Hz.
pub const RESPONSE_VERIFY_MIN_HZ: f64 = 100.0;
/// Upper edge of the response verification band, in Hz.
pub const RESPONSE_VERIFY_MAX_HZ: f64 = 10_000.0;
/// Lower edge of the diagnostic low-frequency band, in Hz.
pub const RESPONSE_LOW_VERIFY_MIN_HZ: f64 = 20.0;
/// Upper edge of the diagnostic low-frequency band, in Hz.
pub const RESPONSE_LOW_VERIFY_MAX_HZ: f64 = 100.0;

/// A model curve found in the local measurement directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelEntry {
    /// Model name (the CSV file stem).
    pub name: String,
    /// Full path to the CSV file.
    pub path: PathBuf,
}

/// Errors from scanning, loading or building profiles from measurement files.
#[derive(Debug)]
pub enum LibraryError {
    /// The measurement directory could not be read.
    ReadDir { path: PathBuf, message: String },
    /// A measurement file could not be read.
    ReadFile { path: PathBuf, message: String },
    /// A measurement CSV could not be parsed.
    ParseMeasurement { path: PathBuf, message: String },
    /// The requested model is not in the measurement directory.
    ModelNotFound {
        name: String,
        dir: PathBuf,
        available: Vec<String>,
    },
    /// A model name could not be derived from a path.
    ModelNameFromPath { path: PathBuf },
    /// FIR synthesis failed.
    Synthesis(String),
    /// The synthesized response missed the target beyond tolerance.
    Tolerance { error_db: f64, tolerance_db: f64 },
    /// The resulting profile failed validation.
    Validation(ProfileError),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadDir { path, message } => {
                write!(formatter, "failed to read {}: {message}", path.display())
            }
            Self::ReadFile { path, message } => {
                write!(formatter, "failed to read {}: {message}", path.display())
            }
            Self::ParseMeasurement { path, message } => {
                write!(
                    formatter,
                    "invalid measurement {}: {message}",
                    path.display()
                )
            }
            Self::ModelNotFound {
                name,
                dir,
                available,
            } => {
                let list = if available.is_empty() {
                    "(none)".to_string()
                } else {
                    available.join(", ")
                };
                write!(
                    formatter,
                    "model '{name}' not found in {}; available: {list}",
                    dir.display()
                )
            }
            Self::ModelNameFromPath { path } => write!(
                formatter,
                "cannot derive a model name from {}",
                path.display()
            ),
            Self::Synthesis(message) => write!(formatter, "FIR synthesis failed: {message}"),
            Self::Tolerance {
                error_db,
                tolerance_db,
            } => write!(
                formatter,
                "filter misses target by {error_db:.3} dB; tolerance is ±{tolerance_db:.1} dB between {RESPONSE_VERIFY_MIN_HZ:.0} Hz and {RESPONSE_VERIFY_MAX_HZ:.0} Hz"
            ),
            Self::Validation(error) => write!(formatter, "invalid profile: {error}"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<ProfileError> for LibraryError {
    fn from(error: ProfileError) -> Self {
        Self::Validation(error)
    }
}

impl From<crate::ValidationError> for LibraryError {
    fn from(error: crate::ValidationError) -> Self {
        Self::Validation(ProfileError::Validation(error))
    }
}

/// Lists all `.csv` measurement curves in `dir`, sorted by model name.
///
/// A missing directory is treated as an empty library.
pub fn list_models(dir: &Path) -> Result<Vec<ModelEntry>, LibraryError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(LibraryError::ReadDir {
                path: dir.to_path_buf(),
                message: error.to_string(),
            });
        }
    };
    let mut models = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                return Err(LibraryError::ReadDir {
                    path: dir.to_path_buf(),
                    message: error.to_string(),
                });
            }
        };
        let path = entry.path();
        let is_csv = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"));
        if !is_csv {
            continue;
        }
        let Some(name) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        models.push(ModelEntry { name, path });
    }
    models.sort_by_key(|model| model.name.to_lowercase());
    Ok(models)
}

/// Finds a model by its exact CSV file stem.
pub fn find_model(dir: &Path, name: &str) -> Result<ModelEntry, LibraryError> {
    let models = list_models(dir)?;
    if let Some(model) = models.iter().find(|model| model.name == name) {
        return Ok(model.clone());
    }
    let available = models.into_iter().map(|model| model.name).collect();
    Err(LibraryError::ModelNotFound {
        name: name.to_string(),
        dir: dir.to_path_buf(),
        available,
    })
}

/// Reads and parses a model's CSV curve.
pub fn load_measurement(entry: &ModelEntry) -> Result<Measurement, LibraryError> {
    let text = fs::read_to_string(&entry.path).map_err(|error| LibraryError::ReadFile {
        path: entry.path.clone(),
        message: error.to_string(),
    })?;
    Measurement::parse_csv(&text).map_err(|error| LibraryError::ParseMeasurement {
        path: entry.path.clone(),
        message: error.to_string(),
    })
}

/// Derives a model name from a CSV path's file stem.
pub fn model_name_from_path(path: &Path) -> Result<String, LibraryError> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::trim)
        .filter(|stem| !stem.is_empty())
        .map(str::to_string)
        .ok_or_else(|| LibraryError::ModelNameFromPath {
            path: path.to_path_buf(),
        })
}

/// Converts a model name to a lowercase ASCII slug (used in profile ids and cache names).
pub fn slug(text: &str) -> String {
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

/// Result of building a profile from a source/target measurement pair.
#[derive(Debug, Clone)]
pub struct BuiltProfile {
    /// The validated profile with synthesized FIR coefficients.
    pub profile: Profile,
    /// Worst smoothed response error between 100 Hz and 10 kHz, in dB.
    pub response_error_db: f64,
    /// Diagnostic worst response error between 20 Hz and 100 Hz, in dB.
    pub low_frequency_response_error_db: f64,
    /// Maximum correction gain of the target curve, in dB.
    pub max_gain_db: f64,
}

/// Computes the worst magnitude response error against the smoothed target curve.
///
/// `CorrectionCurve::gain_db` is already a 1/3-octave-smoothed target; the
/// FIR's actual magnitude response is compared to it directly. Smoothing the
/// response a second time made narrow physical peaks (for example an 8 kHz
/// measurement resonance or a +/-12 dB clamp plateau) fail the tolerance even
/// when the filter matched the curve within a fraction of a dB.
pub fn max_response_error_db(coefficients: &[f64], curve: &CorrectionCurve) -> f64 {
    max_response_error_in_range_db(
        coefficients,
        curve,
        RESPONSE_VERIFY_MIN_HZ,
        RESPONSE_VERIFY_MAX_HZ,
    )
}

/// Diagnostic worst response error in the low-frequency band (20-100 Hz).
///
/// This is reported separately and never gates profile acceptance.
pub fn max_low_frequency_response_error_db(coefficients: &[f64], curve: &CorrectionCurve) -> f64 {
    max_response_error_in_range_db(
        coefficients,
        curve,
        RESPONSE_LOW_VERIFY_MIN_HZ,
        RESPONSE_LOW_VERIFY_MAX_HZ,
    )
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

/// Builds a validated FIR profile for the source/target models and reports the response error.
pub fn build_profile(
    source_model: &str,
    target_model: &str,
    source: &Measurement,
    target: &Measurement,
    taps: usize,
    provenance: Provenance,
    licensing: Licensing,
) -> Result<BuiltProfile, LibraryError> {
    if !crate::is_supported_fir_taps(taps) {
        return Err(LibraryError::Synthesis(format!(
            "unsupported FIR length {taps}; expected one of 2048, 4096, 8192"
        )));
    }
    let curve = correction_curve(source, target);
    let coefficients = dsp_core::design_minimum_phase_fir(
        &curve.frequencies_hz,
        &curve.gain_db,
        SAMPLE_RATE_HZ,
        taps,
    )
    .map_err(|error| LibraryError::Synthesis(error.to_string()))?;
    let response_error_db = max_response_error_db(&coefficients, &curve);
    if response_error_db > RESPONSE_TOLERANCE_DB {
        return Err(LibraryError::Tolerance {
            error_db: response_error_db,
            tolerance_db: RESPONSE_TOLERANCE_DB,
        });
    }
    let low_frequency_response_error_db =
        max_low_frequency_response_error_db(&coefficients, &curve);
    let max_gain_db = curve
        .gain_db
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let profile = Profile {
        id: format!("{}-to-{}", slug(source_model), slug(target_model)),
        name: format!("{source_model} \u{2192} {target_model}"),
        source_model: source_model.to_string(),
        target_model: target_model.to_string(),
        sample_rate_hz: SAMPLE_RATE_HZ,
        provenance,
        filter: FirFilter {
            kind: FilterKind::MinimumPhaseFir,
            taps,
            preamp_db: curve.preamp_db,
            coefficients,
        },
        licensing,
    };
    profile.validate()?;
    Ok(BuiltProfile {
        profile,
        response_error_db,
        low_frequency_response_error_db,
        max_gain_db,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_csv_models_sorted_and_ignores_other_files() {
        let dir = std::env::temp_dir().join(format!("headmorph-library-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir must be created");
        fs::write(
            dir.join("Beyerdynamic DT 770 Pro.csv"),
            "frequency,raw\n20,0\n",
        )
        .unwrap();
        fs::write(dir.join("Denon AH-D7200.csv"), "frequency,raw\n20,0\n").unwrap();
        fs::write(dir.join("README.md"), "not a curve").unwrap();
        let models = list_models(&dir).expect("scan must succeed");
        let names: Vec<&str> = models.iter().map(|model| model.name.as_str()).collect();
        assert_eq!(names, ["Beyerdynamic DT 770 Pro", "Denon AH-D7200"]);
        assert!(models[0].path.ends_with("Beyerdynamic DT 770 Pro.csv"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_directory_is_an_empty_library() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-library-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(list_models(&dir).expect("missing dir must scan").is_empty());
    }

    #[test]
    fn find_model_reports_available_names() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-library-find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir must be created");
        fs::write(dir.join("Model A.csv"), "frequency,raw\n20,0\n").unwrap();
        assert_eq!(
            find_model(&dir, "Model A")
                .expect("model must be found")
                .name,
            "Model A"
        );
        let error = find_model(&dir, "Model B").expect_err("model must be missing");
        assert!(error.to_string().contains("available: Model A"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_a_profile_from_flat_curves() {
        let text = "frequency,raw\n20,0\n20000,0\n";
        let source = Measurement::parse_csv(text).expect("source must parse");
        let target = Measurement::parse_csv(text).expect("target must parse");
        let built = build_profile(
            "Source",
            "Target",
            &source,
            &target,
            crate::FIR_TAPS,
            Provenance {
                source: "test".to_string(),
                rig: "test".to_string(),
                date: "test".to_string(),
            },
            Licensing {
                code: "MIT".to_string(),
                data_note: "test only".to_string(),
            },
        )
        .expect("profile must build");
        assert_eq!(built.profile.id, "source-to-target");
        assert_eq!(built.profile.filter.taps, crate::FIR_TAPS);
        assert!(built.response_error_db < RESPONSE_TOLERANCE_DB);
        assert!(built.profile.filter.preamp_db <= 0.0);
    }

    #[test]
    fn narrow_clipped_peak_builds_within_tolerance() {
        let mut source_text = String::from("frequency,raw\n");
        let mut target_text = String::from("frequency,raw\n");
        let mut frequency_hz = 20.0_f64;
        while frequency_hz <= 20_000.0 {
            let octaves = (frequency_hz / 8_000.0).log2();
            let peak_db = 20.0 * (-0.5 * (octaves / 0.25).powi(2)).exp();
            source_text.push_str(&format!("{frequency_hz:.6},0\n"));
            target_text.push_str(&format!("{frequency_hz:.6},{peak_db:.6}\n"));
            frequency_hz *= 2.0_f64.powf(1.0 / 48.0);
        }
        let source = Measurement::parse_csv(&source_text).expect("source must parse");
        let target = Measurement::parse_csv(&target_text).expect("target must parse");
        let built = build_profile(
            "Flat",
            "Peak",
            &source,
            &target,
            crate::FIR_TAPS,
            Provenance {
                source: "test".to_string(),
                rig: "test".to_string(),
                date: "test".to_string(),
            },
            Licensing {
                code: "MIT".to_string(),
                data_note: "test only".to_string(),
            },
        )
        .expect("narrow clipped peak must build");
        assert!(built.response_error_db < RESPONSE_TOLERANCE_DB);
    }

    #[test]
    fn builds_all_selectable_fir_lengths() {
        let text = "frequency,raw\n20,0\n20000,0\n";
        let source = Measurement::parse_csv(text).expect("source must parse");
        let target = Measurement::parse_csv(text).expect("target must parse");
        for taps in crate::FIR_TAPS_OPTIONS {
            let built = build_profile(
                "Source",
                "Target",
                &source,
                &target,
                taps,
                Provenance {
                    source: "test".to_string(),
                    rig: "test".to_string(),
                    date: "test".to_string(),
                },
                Licensing {
                    code: "MIT".to_string(),
                    data_note: "test only".to_string(),
                },
            )
            .unwrap_or_else(|error| panic!("taps {taps} must build: {error}"));
            assert_eq!(built.profile.filter.taps, taps);
            assert_eq!(built.profile.filter.coefficients.len(), taps);
            assert!(built.response_error_db < RESPONSE_TOLERANCE_DB);
            assert!(built.low_frequency_response_error_db < RESPONSE_TOLERANCE_DB);
        }
    }

    #[test]
    fn rejects_unsupported_fir_length() {
        let text = "frequency,raw\n20,0\n20000,0\n";
        let source = Measurement::parse_csv(text).expect("source must parse");
        let target = Measurement::parse_csv(text).expect("target must parse");
        let error = build_profile(
            "Source",
            "Target",
            &source,
            &target,
            1024,
            Provenance {
                source: "test".to_string(),
                rig: "test".to_string(),
                date: "test".to_string(),
            },
            Licensing {
                code: "MIT".to_string(),
                data_note: "test only".to_string(),
            },
        )
        .expect_err("unsupported taps must fail");
        assert!(error.to_string().contains("unsupported FIR length"));
    }
}

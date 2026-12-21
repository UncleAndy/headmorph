//! Measurement library discovery and on-demand profile resolution.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use profile::{Licensing, Measurement, Profile, Provenance};

use crate::config::AppConfig;
use crate::error::{AppError, AppResult};

const LICENSE_CODE: &str = "MIT";
const LICENSE_DATA_NOTE: &str = "Derived from local headphone measurements; keep out of the repository and do not redistribute until the measurement terms are confirmed.";

/// Lists all available models: bundled catalog plus local CSV files.
pub fn model_names(config: &AppConfig) -> AppResult<(PathBuf, Vec<String>)> {
    let dir = config.measurements_dir()?;
    let models = profile::list_models(&dir)
        .map_err(|error| AppError::new(format!("measurement library: {error}")))?;
    let local: Vec<String> = models.into_iter().map(|model| model.name).collect();
    Ok((dir, crate::catalog::combined_model_names(local)))
}

/// Loads a profile for the configured source/target model pair.
///
/// The profile is built from the two CSV curves and cached under
/// `~/.cache/headmorph/profiles/`; the cache name includes a content hash of both
/// curves, so editing either CSV produces a fresh profile.
pub fn resolve_profile(config: &AppConfig) -> AppResult<Profile> {
    config.validate_for_run()?;
    crate::catalog::ensure_downloaded(config, &config.source_model)?;
    crate::catalog::ensure_downloaded(config, &config.target_model)?;
    let dir = config.measurements_dir()?;
    let source_entry = profile::find_model(&dir, &config.source_model)
        .map_err(|error| AppError::new(error.to_string()))?;
    let target_entry = profile::find_model(&dir, &config.target_model)
        .map_err(|error| AppError::new(error.to_string()))?;
    let source_text = fs::read_to_string(&source_entry.path).map_err(|error| {
        AppError::new(format!(
            "failed to read measurement {}: {error}",
            source_entry.path.display()
        ))
    })?;
    let target_text = fs::read_to_string(&target_entry.path).map_err(|error| {
        AppError::new(format!(
            "failed to read measurement {}: {error}",
            target_entry.path.display()
        ))
    })?;

    let hash = profile_cache_hash(&source_text, &target_text, config.fir_taps);
    let cache_dir = AppConfig::cache_dir()?;
    let cache_path = cache_dir.join(format!(
        "{}__{}-{hash:016x}.toml",
        profile::slug(&source_entry.name),
        profile::slug(&target_entry.name)
    ));
    if let Ok(text) = fs::read_to_string(&cache_path)
        && let Ok(profile) = Profile::from_toml_str(&text)
        && profile.sample_rate_hz == profile::SAMPLE_RATE_HZ
        && profile.filter.taps == config.fir_taps
    {
        return Ok(profile);
    }

    let source = Measurement::parse_csv(&source_text).map_err(|error| {
        AppError::new(format!(
            "invalid measurement {}: {error}",
            source_entry.path.display()
        ))
    })?;
    let target = Measurement::parse_csv(&target_text).map_err(|error| {
        AppError::new(format!(
            "invalid measurement {}: {error}",
            target_entry.path.display()
        ))
    })?;
    let built = profile::build_profile(
        &source_entry.name,
        &target_entry.name,
        &source,
        &target,
        config.fir_taps,
        Provenance {
            source: format!(
                "local measurement library: {} and {}",
                source_entry
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("source"),
                target_entry
                    .path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("target")
            ),
            rig: "measurement rig not stated in the CSV".to_string(),
            date: "local measurement snapshot".to_string(),
        },
        Licensing {
            code: LICENSE_CODE.to_string(),
            data_note: LICENSE_DATA_NOTE.to_string(),
        },
    )
    .map_err(|error| AppError::new(error.to_string()))?;

    if let Err(error) = write_cache(&cache_path, &built.profile) {
        eprintln!("warning: failed to write profile cache: {error}");
    }
    Ok(built.profile)
}

fn profile_cache_hash(source_text: &str, target_text: &str, fir_taps: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    source_text.hash(&mut hasher);
    target_text.hash(&mut hasher);
    fir_taps.hash(&mut hasher);
    hasher.finish()
}

fn write_cache(path: &PathBuf, profile: &Profile) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            AppError::new(format!("failed to create {}: {error}", parent.display()))
        })?;
    }
    let text = profile
        .to_toml_string()
        .map_err(|error| AppError::new(format!("failed to serialize profile: {error}")))?;
    fs::write(path, text)
        .map_err(|error| AppError::new(format!("failed to write {}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AppConfig {
        AppConfig {
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            output: "out".to_string(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: profile::FIR_TAPS,
            language: crate::i18n::Language::Russian,
        }
    }

    #[test]
    fn model_names_lists_csv_stems() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-models-{}-list", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        fs::write(dir.join("Alpha.csv"), "frequency,raw\n20,0\n").expect("write");
        fs::write(dir.join("Beta.csv"), "frequency,raw\n20,0\n").expect("write");
        let mut config = test_config();
        config.measurements_dir = dir.to_string_lossy().into_owned();
        let (reported, names) = model_names(&config).expect("names must list");
        assert_eq!(reported, dir);
        assert!(names.contains(&"Alpha".to_string()));
        assert!(names.contains(&"Beta".to_string()));
        assert!(names.contains(&"Denon AH-D7200".to_string()));
        assert!(names.len() > 500, "catalog models must be listed");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_profile_rejects_missing_model() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-models-{}-missing", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let mut config = test_config();
        config.measurements_dir = dir.to_string_lossy().into_owned();
        let error = resolve_profile(&config).expect_err("must fail");
        assert!(error.to_string().contains("model 'Source' not found"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_cache_key_changes_with_fir_taps() {
        let a = profile_cache_hash("frequency,raw\n20,0\n", "frequency,raw\n20,0\n", 2_048);
        let b = profile_cache_hash("frequency,raw\n20,0\n", "frequency,raw\n20,0\n", 4_096);
        assert_ne!(a, b);
    }
}

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::i18n::Language;

fn default_fir_taps() -> usize {
    profile::FIR_TAPS
}

/// Persistent HeadMorph configuration stored in `~/.config/headmorph/config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    /// Model being corrected (CSV stem in the measurement library).
    #[serde(default)]
    pub source_model: String,
    /// Target sound model (CSV stem in the measurement library).
    #[serde(default)]
    pub target_model: String,
    /// cpal PipeWire device id (`node.name`) of the selected physical output.
    #[serde(default)]
    pub output: String,
    /// Optional override of the measurement library directory.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub measurements_dir: String,
    /// Legacy stage-4 profile path, read only to migrate old configs on load.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// FIR length for generated correction profiles: 2048, 4096 or 8192 taps.
    #[serde(default = "default_fir_taps")]
    pub fir_taps: usize,
    /// Interface language (`en`, `ru`, `de`, `fr`, `es`, `sr_latn`, `it`).
    #[serde(default)]
    pub language: Language,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            source_model: String::new(),
            target_model: String::new(),
            output: String::new(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: default_fir_taps(),
            language: Language::English,
        }
    }
}

impl AppConfig {
    fn validate_fir_taps(&self) -> AppResult<()> {
        if profile::is_supported_fir_taps(self.fir_taps) {
            return Ok(());
        }
        Err(AppError::new(format!(
            "fir_taps must be one of 2048, 4096, 8192 (got {})",
            self.fir_taps
        )))
    }

    /// Parses a configuration from TOML text.
    pub fn from_toml_str(text: &str) -> AppResult<Self> {
        let config: Self = toml::from_str(text)
            .map_err(|error| AppError::new(format!("invalid config: {error}")))?;
        config.validate_fir_taps()?;
        Ok(config)
    }

    /// Serializes the configuration as pretty TOML.
    pub fn to_toml_string(&self) -> AppResult<String> {
        toml::to_string_pretty(self)
            .map_err(|error| AppError::new(format!("failed to serialize config: {error}")))
    }

    /// Loads the configuration, returning an empty one when the file does not exist.
    ///
    /// A legacy `profile = "..."` entry is migrated to `source_model`/`target_model`
    /// from the profile's model fields.
    pub fn load_or_default(path: &Path) -> AppResult<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).map_err(|error| {
            AppError::new(format!("failed to read {}: {error}", path.display()))
        })?;
        let mut config = Self::from_toml_str(&text)?;
        if !config.profile.trim().is_empty()
            && (config.source_model.trim().is_empty() || config.target_model.trim().is_empty())
        {
            let profile_text = fs::read_to_string(&config.profile).map_err(|error| {
                AppError::new(format!(
                    "failed to read legacy profile {}: {error}",
                    config.profile
                ))
            })?;
            let legacy = profile::Profile::from_toml_str(&profile_text).map_err(|error| {
                AppError::new(format!(
                    "invalid legacy profile {}: {error}",
                    config.profile
                ))
            })?;
            if config.source_model.trim().is_empty() {
                config.source_model = legacy.source_model;
            }
            if config.target_model.trim().is_empty() {
                config.target_model = legacy.target_model;
            }
            config.profile.clear();
        }
        Ok(config)
    }

    /// Writes the configuration, creating parent directories if needed.
    pub fn save(&self, path: &Path) -> AppResult<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| {
                AppError::new(format!("failed to create {}: {error}", parent.display()))
            })?;
        }
        let text = self.to_toml_string()?;
        fs::write(path, text)
            .map_err(|error| AppError::new(format!("failed to write {}: {error}", path.display())))
    }

    /// Checks that models and a physical output are configured.
    pub fn validate_for_run(&self) -> AppResult<()> {
        self.validate_fir_taps()?;
        if self.source_model.trim().is_empty() {
            return Err(AppError::new(
                "source headphones model is not configured; run: headmorph models; headmorph set-source <model>",
            ));
        }
        if self.target_model.trim().is_empty() {
            return Err(AppError::new(
                "target sound model is not configured; run: headmorph models; headmorph set-target <model>",
            ));
        }
        if self.output.trim().is_empty() {
            return Err(AppError::new(
                "physical output is not configured; run: headmorph outputs; headmorph set-output <substring>",
            ));
        }
        if self.source_model.trim() == self.target_model.trim() {
            return Err(AppError::new(
                "source headphones model and target sound model must differ",
            ));
        }
        Ok(())
    }

    /// Default config path: `$XDG_CONFIG_HOME/headmorph/config.toml` or `$HOME/.config/headmorph/config.toml`.
    pub fn default_path() -> AppResult<PathBuf> {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("headmorph").join("config.toml"));
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("headmorph")
                .join("config.toml"));
        }
        #[cfg(windows)]
        if let Some(appdata) = env::var_os("APPDATA")
            && !appdata.is_empty()
        {
            return Ok(PathBuf::from(appdata).join("headmorph").join("config.toml"));
        }
        Err(AppError::new(
            "cannot determine config path: set XDG_CONFIG_HOME, HOME or APPDATA, or pass --config <path>",
        ))
    }

    /// Measurement library directory: configured override, else
    /// `$XDG_DATA_HOME/headmorph/measurements` or `$HOME/.local/share/headmorph/measurements`.
    pub fn measurements_dir(&self) -> AppResult<PathBuf> {
        if !self.measurements_dir.trim().is_empty() {
            return Ok(PathBuf::from(self.measurements_dir.trim()));
        }
        if let Some(xdg) = env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("headmorph").join("measurements"));
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("headmorph")
                .join("measurements"));
        }
        #[cfg(windows)]
        if let Some(local) = env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return Ok(PathBuf::from(local).join("headmorph").join("measurements"));
        }
        Err(AppError::new(
            "cannot determine measurements directory: set XDG_DATA_HOME, HOME or LOCALAPPDATA, or measurements_dir in config",
        ))
    }

    /// Cache directory for generated pair profiles:
    /// `$XDG_CACHE_HOME/headmorph/profiles` or `$HOME/.cache/headmorph/profiles`.
    pub fn cache_dir() -> AppResult<PathBuf> {
        if let Some(xdg) = env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("headmorph").join("profiles"));
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".cache")
                .join("headmorph")
                .join("profiles"));
        }
        #[cfg(windows)]
        if let Some(local) = env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return Ok(PathBuf::from(local).join("headmorph").join("profiles"));
        }
        Err(AppError::new(
            "cannot determine cache directory: set XDG_CACHE_HOME, HOME or LOCALAPPDATA",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_roundtrip_preserves_the_config() {
        let config = AppConfig {
            source_model: "Denon AH-D7200".to_string(),
            target_model: "Beyerdynamic DT 770 Pro".to_string(),
            output: "alsa_output.usb-test.analog-stereo".to_string(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: 4_096,
            language: Language::German,
        };
        let text = config.to_toml_string().expect("serialization must succeed");
        let parsed = AppConfig::from_toml_str(&text).expect("parsing must succeed");
        assert_eq!(parsed, config);
    }

    #[test]
    fn missing_fields_default_to_empty() {
        let parsed = AppConfig::from_toml_str("").expect("empty config must parse");
        assert_eq!(parsed, AppConfig::default());
        let parsed = AppConfig::from_toml_str("output = \"alsa_output.test\"\n")
            .expect("partial config must parse");
        assert!(parsed.source_model.is_empty());
        assert_eq!(parsed.output, "alsa_output.test");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(AppConfig::from_toml_str("unknown = 1\n").is_err());
    }

    #[test]
    fn fir_taps_defaults_to_2048_for_old_configs() {
        let parsed = AppConfig::from_toml_str("output = \"out\"\n").expect("old config");
        assert_eq!(parsed.fir_taps, profile::FIR_TAPS);
    }

    #[test]
    fn rejects_unsupported_fir_taps() {
        assert!(AppConfig::from_toml_str("fir_taps = 1024\n").is_err());
        let mut config = AppConfig {
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            output: "out".to_string(),
            ..AppConfig::default()
        };
        config.fir_taps = 1234;
        assert!(config.validate_for_run().is_err());
    }

    #[test]
    fn language_defaults_to_english_and_roundtrips() {
        let parsed = AppConfig::from_toml_str("output = \"out\"\n").expect("old config");
        assert_eq!(parsed.language, Language::English);
        let parsed = AppConfig::from_toml_str("language = \"ru\"\n").expect("russian");
        assert_eq!(parsed.language, Language::Russian);
        let parsed = AppConfig::from_toml_str("language = \"sr_latn\"\n").expect("serbian");
        assert_eq!(parsed.language, Language::SerbianLatin);
        assert!(AppConfig::from_toml_str("language = \"xx\"\n").is_err());
    }

    #[test]
    fn validate_for_run_requires_models_and_output() {
        let empty = AppConfig::default();
        assert!(empty.validate_for_run().is_err());
        let no_output = AppConfig {
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            output: String::new(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: profile::FIR_TAPS,
            language: Language::Russian,
        };
        assert!(no_output.validate_for_run().is_err());
        let complete = AppConfig {
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            output: "alsa_output.test".to_string(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: profile::FIR_TAPS,
            language: Language::Russian,
        };
        assert!(complete.validate_for_run().is_ok());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let directory =
            std::env::temp_dir().join(format!("headmorph-config-test-{}", std::process::id()));
        let path = directory.join("config.toml");
        let config = AppConfig {
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            output: "alsa_output.test".to_string(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: profile::FIR_TAPS,
            language: Language::Russian,
        };
        config.save(&path).expect("save must succeed");
        let loaded = AppConfig::load_or_default(&path).expect("load must succeed");
        assert_eq!(loaded, config);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn legacy_profile_path_migrates_to_models() {
        let directory =
            std::env::temp_dir().join(format!("headmorph-migrate-test-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("dir must be created");
        let profile_path = directory.join("legacy.toml");
        let profile = profile::Profile {
            id: "source-to-target".to_string(),
            name: "Source → Target".to_string(),
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            sample_rate_hz: 48_000,
            provenance: profile::Provenance {
                source: "test".to_string(),
                rig: "test".to_string(),
                date: "test".to_string(),
            },
            filter: profile::FirFilter {
                kind: profile::FilterKind::MinimumPhaseFir,
                taps: 1,
                preamp_db: -1.0,
                coefficients: vec![1.0],
            },
            licensing: profile::Licensing {
                code: "MIT".to_string(),
                data_note: "test".to_string(),
            },
        };
        fs::write(
            &profile_path,
            profile.to_toml_string().expect("profile serialization"),
        )
        .expect("profile write");
        let config_path = directory.join("config.toml");
        fs::write(
            &config_path,
            format!(
                "profile = \"{}\"\noutput = \"out\"\n",
                profile_path.display()
            ),
        )
        .expect("config write");
        let config = AppConfig::load_or_default(&config_path).expect("must load");
        assert_eq!(config.source_model, "Source");
        assert_eq!(config.target_model, "Target");
        assert_eq!(config.output, "out");
        assert!(config.profile.is_empty());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn rejects_identical_source_and_target_models() {
        let config = AppConfig {
            source_model: "Denon AH-D7200".to_string(),
            target_model: "Denon AH-D7200".to_string(),
            output: "out".to_string(),
            measurements_dir: String::new(),
            profile: String::new(),
            fir_taps: profile::FIR_TAPS,
            language: Language::Russian,
        };
        let error = config
            .validate_for_run()
            .expect_err("equal models must fail");
        assert!(error.to_string().contains("must differ"), "{error}");
    }
}

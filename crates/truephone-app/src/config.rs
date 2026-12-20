use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// Persistent TruePhone configuration stored in `~/.config/truephone/config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    /// Path to the correction profile (TOML).
    #[serde(default)]
    pub profile: String,
    /// cpal PipeWire device id (`node.name`) of the selected physical output.
    #[serde(default)]
    pub output: String,
}

impl AppConfig {
    /// Parses a configuration from TOML text.
    pub fn from_toml_str(text: &str) -> AppResult<Self> {
        toml::from_str(text).map_err(|error| AppError::new(format!("invalid config: {error}")))
    }

    /// Serializes the configuration as pretty TOML.
    pub fn to_toml_string(&self) -> AppResult<String> {
        toml::to_string_pretty(self)
            .map_err(|error| AppError::new(format!("failed to serialize config: {error}")))
    }

    /// Loads the configuration, returning an empty one when the file does not exist.
    pub fn load_or_default(path: &Path) -> AppResult<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).map_err(|error| {
            AppError::new(format!("failed to read {}: {error}", path.display()))
        })?;
        Self::from_toml_str(&text)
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

    /// Checks that both a profile and a physical output are configured.
    pub fn validate_for_run(&self) -> AppResult<()> {
        if self.profile.trim().is_empty() {
            return Err(AppError::new(
                "profile is not configured; run: truephone-app set-profile <profile.toml>",
            ));
        }
        if self.output.trim().is_empty() {
            return Err(AppError::new(
                "physical output is not configured; run: truephone-app outputs; truephone-app set-output <substring>",
            ));
        }
        Ok(())
    }

    /// Default config path: `$XDG_CONFIG_HOME/truephone/config.toml` or `$HOME/.config/truephone/config.toml`.
    pub fn default_path() -> AppResult<PathBuf> {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Ok(PathBuf::from(xdg).join("truephone").join("config.toml"));
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return Ok(PathBuf::from(home)
                .join(".config")
                .join("truephone")
                .join("config.toml"));
        }
        Err(AppError::new(
            "cannot determine config path: set XDG_CONFIG_HOME or HOME, or pass --config <path>",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_roundtrip_preserves_the_config() {
        let config = AppConfig {
            profile: "/tmp/profile.toml".to_string(),
            output: "alsa_output.usb-test.analog-stereo".to_string(),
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
        assert!(parsed.profile.is_empty());
        assert_eq!(parsed.output, "alsa_output.test");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        assert!(AppConfig::from_toml_str("unknown = 1\n").is_err());
    }

    #[test]
    fn validate_for_run_requires_profile_and_output() {
        let empty = AppConfig::default();
        assert!(empty.validate_for_run().is_err());
        let no_output = AppConfig {
            profile: "/tmp/p.toml".to_string(),
            output: String::new(),
        };
        assert!(no_output.validate_for_run().is_err());
        let complete = AppConfig {
            profile: "/tmp/p.toml".to_string(),
            output: "alsa_output.test".to_string(),
        };
        assert!(complete.validate_for_run().is_ok());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let directory =
            std::env::temp_dir().join(format!("truephone-config-test-{}", std::process::id()));
        let path = directory.join("config.toml");
        let config = AppConfig {
            profile: "/tmp/profile.toml".to_string(),
            output: "alsa_output.test".to_string(),
        };
        config.save(&path).expect("save must succeed");
        let loaded = AppConfig::load_or_default(&path).expect("load must succeed");
        assert_eq!(loaded, config);
        let _ = fs::remove_dir_all(&directory);
    }
}

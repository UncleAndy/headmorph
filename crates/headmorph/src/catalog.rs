//! Catalog of available headphone measurements and on-demand CSV download.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use profile::Measurement;

use crate::config::AppConfig;
use crate::error::{AppError, AppResult};

/// Semicolon-separated catalog bundled into the binary: `model;url`.
const CATALOG_CSV: &str = include_str!("../data/models.csv");

/// One model in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogModel {
    /// Model name (CSV file stem).
    pub name: String,
    /// Raw URL of the measurement CSV.
    pub url: String,
}

/// Parses the bundled catalog.
pub fn models() -> Vec<CatalogModel> {
    let mut models = Vec::new();
    for line in CATALOG_CSV.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == "model;url" {
            continue;
        }
        let Some((name, url)) = line.split_once(';') else {
            continue;
        };
        let name = name.trim();
        let url = url.trim();
        if !name.is_empty() && !url.is_empty() {
            models.push(CatalogModel {
                name: name.to_string(),
                url: url.to_string(),
            });
        }
    }
    models
}

/// Catalog model names.
pub fn names() -> Vec<String> {
    models().into_iter().map(|model| model.name).collect()
}

/// Looks up a download URL by exact model name.
pub fn url_for(name: &str) -> Option<String> {
    models()
        .into_iter()
        .find(|model| model.name == name)
        .map(|model| model.url)
}

/// Ensures the CSV for `name` is present in the configured measurements directory.
///
/// Existing local files are returned unchanged. Missing catalog models are
/// downloaded from their catalog URL into `<measurements>/<name>.csv`, validated
/// as `frequency,raw` measurements and written atomically.
pub fn ensure_downloaded(config: &AppConfig, name: &str) -> AppResult<PathBuf> {
    let name = name.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(AppError::new(format!("invalid model name: {name:?}")));
    }
    let dir = config.measurements_dir()?;
    let path = dir.join(format!("{name}.csv"));
    if path.is_file() {
        return Ok(path);
    }
    let url = url_for(name).ok_or_else(|| {
        AppError::new(format!(
            "model '{name}' not found in catalog and no downloaded CSV in {}",
            dir.display()
        ))
    })?;
    fs::create_dir_all(&dir).map_err(|error| {
        AppError::new(format!(
            "failed to create measurements directory {}: {error}",
            dir.display()
        ))
    })?;
    let temp = dir.join(format!(".{name}.csv.download"));
    let _ = fs::remove_file(&temp);
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "2",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "-o",
        ])
        .arg(&temp)
        .arg(&url)
        .output()
        .map_err(|error| AppError::new(format!("failed to run curl for '{name}': {error}")))?;
    if !output.status.success() {
        let _ = fs::remove_file(&temp);
        return Err(AppError::new(format!(
            "failed to download model '{name}' from {url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let text = match fs::read_to_string(&temp) {
        Ok(text) => text,
        Err(error) => {
            let _ = fs::remove_file(&temp);
            return Err(AppError::new(format!(
                "failed to read downloaded measurement for '{name}': {error}"
            )));
        }
    };
    if let Err(error) = Measurement::parse_csv(&text) {
        let _ = fs::remove_file(&temp);
        return Err(AppError::new(format!(
            "downloaded CSV for '{name}' is not a valid measurement: {error}"
        )));
    }
    fs::rename(&temp, &path).map_err(|error| {
        let _ = fs::remove_file(&temp);
        AppError::new(format!(
            "failed to install downloaded measurement {}: {error}",
            path.display()
        ))
    })?;
    Ok(path)
}

/// Union of catalog models and additional local CSV models, sorted case-insensitively.
pub fn combined_model_names(local: Vec<String>) -> Vec<String> {
    let mut set: BTreeSet<String> = names().into_iter().collect();
    set.extend(local);
    let mut names: Vec<String> = set.into_iter().collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_contains_expected_models() {
        let models = models();
        assert!(
            models.len() > 500,
            "catalog has only {} models",
            models.len()
        );
        let denon = models
            .iter()
            .find(|model| model.name == "Denon AH-D7200")
            .expect("Denon AH-D7200 must be in the catalog");
        assert!(
            denon
                .url
                .starts_with("https://raw.githubusercontent.com/jaakkopasanen/AutoEq/")
        );
        assert!(denon.url.contains("Denon%20AH-D7200.csv"));
    }

    #[test]
    fn existing_local_file_is_used_without_network() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-catalog-existing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("Alpha.csv");
        fs::write(&path, "frequency,raw\n20,0\n").expect("write");
        let config = AppConfig {
            measurements_dir: dir.to_string_lossy().into_owned(),
            ..AppConfig::default()
        };
        assert_eq!(ensure_downloaded(&config, "Alpha").expect("existing"), path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_missing_model_and_bad_names_are_rejected() {
        let dir =
            std::env::temp_dir().join(format!("headmorph-catalog-unknown-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let config = AppConfig {
            measurements_dir: dir.to_string_lossy().into_owned(),
            ..AppConfig::default()
        };
        let error = ensure_downloaded(&config, "No Such Model").expect_err("must fail");
        assert!(error.to_string().contains("not found in catalog"));
        assert!(ensure_downloaded(&config, "../outside").is_err());
    }
}

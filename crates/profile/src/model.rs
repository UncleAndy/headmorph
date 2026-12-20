use std::fmt;

use serde::{Deserialize, Serialize};

/// A HeadMorph correction profile, serialized as TOML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Stable identifier derived from the model names.
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Model being corrected (the measured source curve).
    pub source_model: String,
    /// Model whose response is the target.
    pub target_model: String,
    /// Sample rate the filter was designed for, in Hz.
    pub sample_rate_hz: u32,
    /// Where the measurement curves came from.
    pub provenance: Provenance,
    /// Filter coefficients and gain staging.
    pub filter: FirFilter,
    /// Licensing notes for the profile and its source data.
    pub licensing: Licensing,
}

/// Source, measurement rig and date of the curves behind a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// Data source of the measurement curves.
    pub source: String,
    /// Measurement rig or its description as published by the source.
    pub rig: String,
    /// Measurement or snapshot date as recorded by the generator.
    pub date: String,
}

/// Supported filter kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    /// Minimum-phase FIR synthesized from the log-magnitude target.
    MinimumPhaseFir,
}

/// FIR coefficients and gain staging of a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirFilter {
    /// Kind of the filter.
    pub kind: FilterKind,
    /// Number of coefficients; must match `coefficients.len()`.
    pub taps: usize,
    /// Preamp in dB applied after convolution; must not be positive.
    pub preamp_db: f64,
    /// Time-domain FIR coefficients.
    pub coefficients: Vec<f64>,
}

/// Licensing notes attached to a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Licensing {
    /// License of the profile itself.
    pub code: String,
    /// Note about the source measurement data.
    pub data_note: String,
}

/// Why a profile failed validation.
#[derive(Debug, Clone, PartialEq)]
pub enum ValidationError {
    /// A required text field is empty or whitespace.
    EmptyField(&'static str),
    /// `sample_rate_hz` is zero.
    ZeroSampleRate,
    /// `filter.taps` is zero.
    ZeroTapCount,
    /// `filter.taps` does not match the coefficient count.
    TapCountMismatch { taps: usize, coefficients: usize },
    /// A coefficient is NaN or infinite.
    NonFiniteCoefficient { index: usize },
    /// The preamp is NaN or infinite.
    NonFinitePreamp,
    /// The preamp is greater than zero.
    PositivePreamp { preamp_db: f64 },
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => write!(formatter, "profile field '{field}' is empty"),
            Self::ZeroSampleRate => write!(formatter, "sample_rate_hz must be positive"),
            Self::ZeroTapCount => write!(formatter, "filter.taps must be positive"),
            Self::TapCountMismatch { taps, coefficients } => write!(
                formatter,
                "filter.taps is {taps} but there are {coefficients} coefficients"
            ),
            Self::NonFiniteCoefficient { index } => {
                write!(
                    formatter,
                    "filter coefficient at index {index} is not finite"
                )
            }
            Self::NonFinitePreamp => write!(formatter, "filter preamp is not finite"),
            Self::PositivePreamp { preamp_db } => {
                write!(
                    formatter,
                    "filter preamp {preamp_db} dB must not be positive"
                )
            }
        }
    }
}

impl std::error::Error for ValidationError {}

/// Errors from parsing, validating or serializing a profile.
#[derive(Debug)]
pub enum ProfileError {
    /// TOML could not be parsed into a profile.
    Parse(toml::de::Error),
    /// The profile could not be serialized to TOML.
    Serialize(toml::ser::Error),
    /// The parsed profile violates the profile invariants.
    Validation(ValidationError),
}

impl fmt::Display for ProfileError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(formatter, "failed to parse profile: {error}"),
            Self::Serialize(error) => write!(formatter, "failed to serialize profile: {error}"),
            Self::Validation(error) => write!(formatter, "invalid profile: {error}"),
        }
    }
}

impl std::error::Error for ProfileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parse(error) => Some(error),
            Self::Serialize(error) => Some(error),
            Self::Validation(error) => Some(error),
        }
    }
}

impl From<toml::de::Error> for ProfileError {
    fn from(error: toml::de::Error) -> Self {
        Self::Parse(error)
    }
}

impl From<toml::ser::Error> for ProfileError {
    fn from(error: toml::ser::Error) -> Self {
        Self::Serialize(error)
    }
}

impl From<ValidationError> for ProfileError {
    fn from(error: ValidationError) -> Self {
        Self::Validation(error)
    }
}

impl Profile {
    /// Validates invariants required before a profile can be used.
    pub fn validate(&self) -> Result<(), ValidationError> {
        let text_fields = [
            ("id", self.id.as_str()),
            ("name", self.name.as_str()),
            ("source_model", self.source_model.as_str()),
            ("target_model", self.target_model.as_str()),
            ("provenance.source", self.provenance.source.as_str()),
            ("provenance.rig", self.provenance.rig.as_str()),
            ("provenance.date", self.provenance.date.as_str()),
            ("licensing.code", self.licensing.code.as_str()),
            ("licensing.data_note", self.licensing.data_note.as_str()),
        ];
        for (field, value) in text_fields {
            if value.trim().is_empty() {
                return Err(ValidationError::EmptyField(field));
            }
        }
        if self.sample_rate_hz == 0 {
            return Err(ValidationError::ZeroSampleRate);
        }
        if self.filter.taps == 0 {
            return Err(ValidationError::ZeroTapCount);
        }
        if self.filter.taps != self.filter.coefficients.len() {
            return Err(ValidationError::TapCountMismatch {
                taps: self.filter.taps,
                coefficients: self.filter.coefficients.len(),
            });
        }
        for (index, &coefficient) in self.filter.coefficients.iter().enumerate() {
            if !coefficient.is_finite() {
                return Err(ValidationError::NonFiniteCoefficient { index });
            }
        }
        if !self.filter.preamp_db.is_finite() {
            return Err(ValidationError::NonFinitePreamp);
        }
        if self.filter.preamp_db > 0.0 {
            return Err(ValidationError::PositivePreamp {
                preamp_db: self.filter.preamp_db,
            });
        }
        Ok(())
    }

    /// Parses TOML and validates the resulting profile.
    pub fn from_toml_str(text: &str) -> Result<Self, ProfileError> {
        let profile: Self = toml::from_str(text)?;
        profile.validate()?;
        Ok(profile)
    }

    /// Validates and serializes the profile as pretty TOML.
    pub fn to_toml_string(&self) -> Result<String, ProfileError> {
        self.validate()?;
        Ok(toml::to_string_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile() -> Profile {
        Profile {
            id: "test-profile".to_string(),
            name: "Test profile".to_string(),
            source_model: "Source".to_string(),
            target_model: "Target".to_string(),
            sample_rate_hz: 48_000,
            provenance: Provenance {
                source: "oratory1990 via AutoEq".to_string(),
                rig: "test rig".to_string(),
                date: "2026-12-20".to_string(),
            },
            filter: FirFilter {
                kind: FilterKind::MinimumPhaseFir,
                taps: 4,
                preamp_db: -1.0,
                coefficients: vec![1.0, 0.0, 0.0, 0.0],
            },
            licensing: Licensing {
                code: "MIT".to_string(),
                data_note: "test only".to_string(),
            },
        }
    }

    #[test]
    fn toml_roundtrip_preserves_the_profile() {
        let profile = sample_profile();
        let text = profile
            .to_toml_string()
            .expect("serialization must succeed");
        let parsed = Profile::from_toml_str(&text).expect("parsing must succeed");
        assert_eq!(parsed, profile);
    }

    #[test]
    fn validation_rejects_bad_filters() {
        let mut profile = sample_profile();
        profile.filter.taps = 8;
        assert_eq!(
            profile.validate(),
            Err(ValidationError::TapCountMismatch {
                taps: 8,
                coefficients: 4
            })
        );

        let mut profile = sample_profile();
        profile.filter.coefficients[1] = f64::NAN;
        assert_eq!(
            profile.validate(),
            Err(ValidationError::NonFiniteCoefficient { index: 1 })
        );

        let mut profile = sample_profile();
        profile.filter.preamp_db = 0.5;
        assert!(matches!(
            profile.validate(),
            Err(ValidationError::PositivePreamp { .. })
        ));

        let mut profile = sample_profile();
        profile.sample_rate_hz = 0;
        assert_eq!(profile.validate(), Err(ValidationError::ZeroSampleRate));

        let mut profile = sample_profile();
        profile.id.clear();
        assert_eq!(profile.validate(), Err(ValidationError::EmptyField("id")));
    }

    #[test]
    fn rejects_unknown_toml_fields() {
        let profile = sample_profile();
        let mut text = profile
            .to_toml_string()
            .expect("serialization must succeed");
        text.push_str("\nunknown_field = 1\n");
        assert!(matches!(
            Profile::from_toml_str(&text),
            Err(ProfileError::Parse(_))
        ));
    }
}

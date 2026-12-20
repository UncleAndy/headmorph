//! Profile data model, measurement curves and provenance for TruePhone.

pub mod library;
pub mod measurement;
pub mod model;

pub use library::{
    BuiltProfile, LibraryError, ModelEntry, RESPONSE_TOLERANCE_DB, RESPONSE_VERIFY_MAX_HZ,
    RESPONSE_VERIFY_MIN_HZ, build_profile, find_model, list_models, load_measurement,
    max_smoothed_response_error_db, model_name_from_path, slug,
};
pub use measurement::{
    CorrectionCurve, Measurement, MeasurementError, correction_curve, grid_with_step,
    log_frequency_grid, preamp_for_gain_db, resample_log, smooth_fractional_octave,
};
pub use model::{
    FilterKind, FirFilter, Licensing, Profile, ProfileError, Provenance, ValidationError,
};

/// Sample rate fixed for the MVP (the virtual sink and the FIR run at 48 kHz).
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Length of the minimum-phase FIR filter in samples.
pub const FIR_TAPS: usize = 2_048;
/// Lower edge of the common log-frequency grid.
pub const GRID_MIN_HZ: f64 = 20.0;
/// Upper edge of the common log-frequency grid.
pub const GRID_MAX_HZ: f64 = 20_000.0;
/// Step of the common log-frequency grid, in octaves (1/48 octave).
pub const GRID_STEP_OCTAVES: f64 = 1.0 / 48.0;
/// Width of the fractional-octave smoothing window (1/3 octave).
pub const SMOOTHING_OCTAVES: f64 = 1.0 / 3.0;
/// Maximum absolute correction gain before the preamp, in decibels.
pub const MAX_GAIN_DB: f64 = 12.0;

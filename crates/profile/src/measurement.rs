use std::fmt;

use crate::{GRID_MAX_HZ, GRID_MIN_HZ, GRID_STEP_OCTAVES, MAX_GAIN_DB, SMOOTHING_OCTAVES};

/// A parsed `frequency,raw` measurement curve.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    frequencies_hz: Vec<f64>,
    levels_db: Vec<f64>,
}

/// Errors from parsing or working with measurement CSVs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasurementError {
    /// The input contained no data rows.
    Empty,
    /// A curve needs at least two points.
    TooFewPoints,
    /// A data line is not exactly two numeric columns.
    InvalidRow { line: usize },
    /// A frequency or level is not a finite number.
    NonFiniteValue { line: usize },
    /// A frequency is zero or negative.
    NonPositiveFrequency { line: usize },
    /// Frequencies are not strictly increasing.
    FrequenciesNotIncreasing { line: usize },
}

impl fmt::Display for MeasurementError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(formatter, "measurement contains no data rows"),
            Self::TooFewPoints => write!(formatter, "measurement needs at least two points"),
            Self::InvalidRow { line } => {
                write!(
                    formatter,
                    "line {line}: expected two numeric columns, frequency and raw"
                )
            }
            Self::NonFiniteValue { line } => {
                write!(formatter, "line {line}: frequency or level is not finite")
            }
            Self::NonPositiveFrequency { line } => {
                write!(formatter, "line {line}: frequency must be positive")
            }
            Self::FrequenciesNotIncreasing { line } => {
                write!(
                    formatter,
                    "line {line}: frequencies must be strictly increasing"
                )
            }
        }
    }
}

impl std::error::Error for MeasurementError {}

impl Measurement {
    /// Parses a two-column CSV with a `frequency,raw` header.
    pub fn parse_csv(text: &str) -> Result<Self, MeasurementError> {
        let mut frequencies_hz = Vec::new();
        let mut levels_db = Vec::new();
        for (row_index, raw_line) in text.lines().enumerate() {
            let line_number = row_index + 1;
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if frequencies_hz.is_empty() && is_header(line) {
                continue;
            }
            let columns: Vec<&str> = line.split(',').map(str::trim).collect();
            if columns.len() != 2 {
                return Err(MeasurementError::InvalidRow { line: line_number });
            }
            let Ok(frequency_hz) = columns[0].parse::<f64>() else {
                return Err(MeasurementError::InvalidRow { line: line_number });
            };
            let Ok(level_db) = columns[1].parse::<f64>() else {
                return Err(MeasurementError::InvalidRow { line: line_number });
            };
            if !frequency_hz.is_finite() || !level_db.is_finite() {
                return Err(MeasurementError::NonFiniteValue { line: line_number });
            }
            if frequency_hz <= 0.0 {
                return Err(MeasurementError::NonPositiveFrequency { line: line_number });
            }
            if let Some(&previous) = frequencies_hz.last()
                && frequency_hz <= previous
            {
                return Err(MeasurementError::FrequenciesNotIncreasing { line: line_number });
            }
            frequencies_hz.push(frequency_hz);
            levels_db.push(level_db);
        }
        if frequencies_hz.is_empty() {
            return Err(MeasurementError::Empty);
        }
        if frequencies_hz.len() < 2 {
            return Err(MeasurementError::TooFewPoints);
        }
        Ok(Self {
            frequencies_hz,
            levels_db,
        })
    }

    /// Frequencies of the measurement points in Hz.
    pub fn frequencies_hz(&self) -> &[f64] {
        &self.frequencies_hz
    }

    /// Levels of the measurement points in dB.
    pub fn levels_db(&self) -> &[f64] {
        &self.levels_db
    }
}

fn is_header(line: &str) -> bool {
    let columns: Vec<&str> = line.split(',').map(str::trim).collect();
    columns.len() == 2
        && columns[0].eq_ignore_ascii_case("frequency")
        && columns[1].eq_ignore_ascii_case("raw")
}

/// The correction curve on the common log-frequency grid.
#[derive(Debug, Clone, PartialEq)]
pub struct CorrectionCurve {
    /// Frequencies of the grid in Hz.
    pub frequencies_hz: Vec<f64>,
    /// `G(f) = L_target(f) - L_source(f)` in dB, clamped to ±12 dB.
    pub gain_db: Vec<f64>,
    /// Preamp in dB derived from the maximum gain.
    pub preamp_db: f64,
}

/// Builds the default common log-frequency grid (20 Hz to 20 kHz, 1/48 octave).
pub fn log_frequency_grid() -> Vec<f64> {
    grid_with_step(GRID_MIN_HZ, GRID_MAX_HZ, GRID_STEP_OCTAVES)
}

/// Builds a log-frequency grid with the given step in octaves.
pub fn grid_with_step(min_hz: f64, max_hz: f64, step_octaves: f64) -> Vec<f64> {
    debug_assert!(min_hz > 0.0 && max_hz > min_hz && step_octaves > 0.0);
    let mut frequencies_hz = Vec::new();
    for index in 0_u32.. {
        let frequency_hz = min_hz * 2f64.powf(f64::from(index) * step_octaves);
        if frequency_hz > max_hz * (1.0 + 1.0e-9) {
            break;
        }
        frequencies_hz.push(frequency_hz);
    }
    frequencies_hz
}

/// Resamples a measurement onto `grid_hz` by linear interpolation in log-frequency.
pub fn resample_log(grid_hz: &[f64], measurement: &Measurement) -> Vec<f64> {
    grid_hz
        .iter()
        .map(|&frequency_hz| {
            interpolate_db(
                &measurement.frequencies_hz,
                &measurement.levels_db,
                frequency_hz,
            )
        })
        .collect()
}

fn interpolate_db(frequencies_hz: &[f64], levels_db: &[f64], frequency_hz: f64) -> f64 {
    if frequency_hz <= frequencies_hz[0] {
        return levels_db[0];
    }
    let last_index = frequencies_hz.len() - 1;
    if frequency_hz >= frequencies_hz[last_index] {
        return levels_db[last_index];
    }
    let upper = frequencies_hz.partition_point(|&value| value <= frequency_hz);
    let lower = upper - 1;
    let position = (frequency_hz.ln() - frequencies_hz[lower].ln())
        / (frequencies_hz[upper].ln() - frequencies_hz[lower].ln());
    levels_db[lower] + position * (levels_db[upper] - levels_db[lower])
}

/// Averages levels over a fractional-octave window centred on each grid point.
///
/// `grid_step_octaves` is the grid spacing and `bandwidth_octaves` the full
/// window width (for example 1/3 octave). Window edges are truncated at the ends.
pub fn smooth_fractional_octave(
    levels_db: &[f64],
    grid_step_octaves: f64,
    bandwidth_octaves: f64,
) -> Vec<f64> {
    if levels_db.is_empty() {
        return Vec::new();
    }
    debug_assert!(grid_step_octaves > 0.0 && bandwidth_octaves > 0.0);
    let half_window = ((bandwidth_octaves / grid_step_octaves) / 2.0).round() as usize;
    levels_db
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let start = index.saturating_sub(half_window);
            let end = (index + half_window + 1).min(levels_db.len());
            let window = &levels_db[start..end];
            window.iter().sum::<f64>() / window.len() as f64
        })
        .collect()
}

/// Preamp that keeps the corrected signal at least 1 dB below full scale.
pub fn preamp_for_gain_db(max_gain_db: f64) -> f64 {
    -(max_gain_db + 1.0)
}

/// Computes `G(f) = L_target(f) - L_source(f)` on the common grid.
///
/// Both measurements are resampled to the grid and smoothed by 1/3 octave; the
/// difference is clamped to ±12 dB and the preamp is derived from its maximum.
pub fn correction_curve(source: &Measurement, target: &Measurement) -> CorrectionCurve {
    let frequencies_hz = log_frequency_grid();
    let source_db = smooth_fractional_octave(
        &resample_log(&frequencies_hz, source),
        GRID_STEP_OCTAVES,
        SMOOTHING_OCTAVES,
    );
    let target_db = smooth_fractional_octave(
        &resample_log(&frequencies_hz, target),
        GRID_STEP_OCTAVES,
        SMOOTHING_OCTAVES,
    );
    let gain_db: Vec<f64> = target_db
        .iter()
        .zip(source_db.iter())
        .map(|(&target_level, &source_level)| {
            (target_level - source_level).clamp(-MAX_GAIN_DB, MAX_GAIN_DB)
        })
        .collect();
    let max_gain_db = gain_db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    CorrectionCurve {
        frequencies_hz,
        gain_db,
        preamp_db: preamp_for_gain_db(max_gain_db),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measurement(frequencies_hz: &[f64], levels_db: &[f64]) -> Measurement {
        let mut text = String::from("frequency,raw\n");
        for (frequency_hz, level_db) in frequencies_hz.iter().zip(levels_db) {
            text.push_str(&format!("{frequency_hz},{level_db}\n"));
        }
        Measurement::parse_csv(&text).expect("test measurement must parse")
    }

    #[test]
    fn parses_csv_with_header_and_comments() {
        let text = "# exported curve\nfrequency,raw\n20,-1.5\n1000,2.0\n";
        let parsed = Measurement::parse_csv(text).expect("csv must parse");
        assert_eq!(parsed.frequencies_hz(), &[20.0, 1000.0]);
        assert_eq!(parsed.levels_db(), &[-1.5, 2.0]);
    }

    #[test]
    fn rejects_bad_rows() {
        assert_eq!(Measurement::parse_csv(""), Err(MeasurementError::Empty));
        assert_eq!(
            Measurement::parse_csv("frequency,raw\n20,1\n"),
            Err(MeasurementError::TooFewPoints)
        );
        assert_eq!(
            Measurement::parse_csv("frequency,raw\n20,1,x\n100,2\n"),
            Err(MeasurementError::InvalidRow { line: 2 })
        );
        assert_eq!(
            Measurement::parse_csv("frequency,raw\n20,1\n100,1\n50,1\n"),
            Err(MeasurementError::FrequenciesNotIncreasing { line: 4 })
        );
        assert_eq!(
            Measurement::parse_csv("frequency,raw\n0,1\n100,2\n"),
            Err(MeasurementError::NonPositiveFrequency { line: 2 })
        );
    }

    #[test]
    fn default_grid_spans_twenty_to_twenty_kilohertz() {
        let grid = log_frequency_grid();
        assert_eq!(grid.len(), 479);
        assert!((grid[0] - 20.0).abs() < 1.0e-12);
        let last = grid.last().copied().expect("grid is not empty");
        assert!(last <= 20_000.0);
        assert!(last > 19_800.0);
        assert!(grid.windows(2).all(|pair| pair[1] > pair[0]));
    }

    #[test]
    fn smooths_over_the_requested_bandwidth() {
        let levels = [0.0, 0.0, 12.0, 0.0, 0.0];
        let smoothed = smooth_fractional_octave(&levels, 1.0, 2.0);
        assert_eq!(smoothed, vec![0.0, 4.0, 4.0, 4.0, 0.0]);
    }

    #[test]
    fn resamples_in_log_frequency() {
        let curve = measurement(&[100.0, 400.0], &[0.0, 12.0]);
        let resampled = resample_log(&[200.0, 800.0, 50.0], &curve);
        assert!((resampled[0] - 6.0).abs() < 1.0e-9);
        assert!((resampled[1] - 12.0).abs() < 1.0e-12);
        assert!(resampled[2].abs() < 1.0e-12);
    }

    #[test]
    fn flat_difference_is_zero_and_preamp_is_minus_one() {
        let source = measurement(&[20.0, 20_000.0], &[0.0, 0.0]);
        let target = measurement(&[20.0, 20_000.0], &[0.0, 0.0]);
        let curve = correction_curve(&source, &target);
        assert!(curve.gain_db.iter().all(|&gain| gain.abs() < 1.0e-12));
        assert!((curve.preamp_db - (-1.0)).abs() < 1.0e-12);
    }

    #[test]
    fn correction_direction_is_target_minus_source() {
        let source = measurement(
            &[20.0, 500.0, 1_000.0, 4_000.0, 8_000.0, 12_000.0, 20_000.0],
            &[0.0, 0.0, 6.0, 6.0, 6.0, 0.0, 0.0],
        );
        let target = measurement(&[20.0, 20_000.0], &[0.0, 0.0]);
        let curve = correction_curve(&source, &target);
        let index = curve
            .frequencies_hz
            .iter()
            .enumerate()
            .min_by(|a, b| {
                (a.1 - 4_000.0)
                    .abs()
                    .partial_cmp(&(b.1 - 4_000.0).abs())
                    .expect("finite frequencies")
            })
            .map(|(index, _)| index)
            .expect("grid is not empty");
        // Source has a +6 dB bump at 4 kHz and target is flat: the filter
        // must cut 4 kHz, and the reverse pair must boost it.
        assert!(
            curve.gain_db[index] < -4.0,
            "source bump must be attenuated, got {}",
            curve.gain_db[index]
        );
        let reverse = correction_curve(&target, &source);
        assert!(
            reverse.gain_db[index] > 4.0,
            "target bump must be boosted, got {}",
            reverse.gain_db[index]
        );
    }

    #[test]
    fn clamps_large_gains_and_derives_the_preamp() {
        let source = measurement(&[20.0, 20_000.0], &[0.0, 0.0]);
        let target = measurement(&[20.0, 20_000.0], &[30.0, 30.0]);
        let curve = correction_curve(&source, &target);
        assert!(
            curve
                .gain_db
                .iter()
                .all(|&gain| (gain - 12.0).abs() < 1.0e-12)
        );
        assert!((curve.preamp_db - (-13.0)).abs() < 1.0e-12);
        assert!(curve.preamp_db <= 0.0);
    }
}

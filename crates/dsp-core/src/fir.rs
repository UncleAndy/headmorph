use std::fmt;

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

/// Error returned when a target magnitude curve cannot be turned into a filter.
#[derive(Debug, Clone, PartialEq)]
pub enum FirError {
    /// The frequency and gain arrays are empty.
    EmptyCurve,
    /// The frequency and gain arrays have different lengths.
    CurveLengthMismatch { frequencies: usize, gains: usize },
    /// A frequency or gain value is not finite.
    NonFiniteCurve { index: usize },
    /// A frequency is zero or negative.
    InvalidFrequency { index: usize },
    /// Frequencies are not strictly increasing.
    NotIncreasing { index: usize },
    /// The sample rate is zero.
    InvalidSampleRate(u32),
    /// The tap count must be even and at least 16.
    InvalidTapCount(usize),
    /// The synthesized filter contains a non-finite coefficient.
    NonFiniteCoefficient { index: usize },
}

impl fmt::Display for FirError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCurve => write!(formatter, "target curve is empty"),
            Self::CurveLengthMismatch { frequencies, gains } => {
                write!(
                    formatter,
                    "target curve has {frequencies} frequencies but {gains} gains"
                )
            }
            Self::NonFiniteCurve { index } => {
                write!(
                    formatter,
                    "target curve value at index {index} is not finite"
                )
            }
            Self::InvalidFrequency { index } => {
                write!(
                    formatter,
                    "target curve frequency at index {index} must be positive"
                )
            }
            Self::NotIncreasing { index } => write!(
                formatter,
                "target curve frequency at index {index} is not greater than the previous one"
            ),
            Self::InvalidSampleRate(sample_rate_hz) => {
                write!(formatter, "sample rate {sample_rate_hz} Hz is invalid")
            }
            Self::InvalidTapCount(taps) => write!(
                formatter,
                "tap count {taps} is invalid; expected an even number of at least 16"
            ),
            Self::NonFiniteCoefficient { index } => {
                write!(
                    formatter,
                    "synthesized coefficient at index {index} is not finite"
                )
            }
        }
    }
}

impl std::error::Error for FirError {}

/// Designs a minimum-phase FIR filter whose magnitude matches a target curve.
///
/// `frequencies_hz` must be positive and strictly increasing, and `gains_db` has
/// the same length. Frequencies outside the curve are clamped to the nearest
/// endpoint. The coefficients are synthesized with the real-cepstrum method
/// from `taps` uniformly spaced log-magnitude samples, including DC and Nyquist.
pub fn design_minimum_phase_fir(
    frequencies_hz: &[f64],
    gains_db: &[f64],
    sample_rate_hz: u32,
    taps: usize,
) -> Result<Vec<f64>, FirError> {
    validate_inputs(frequencies_hz, gains_db, sample_rate_hz, taps)?;

    let half = taps / 2;
    let sample_rate = f64::from(sample_rate_hz);
    let ln_db = std::f64::consts::LN_10 / 20.0;

    let mut log_magnitude = vec![Complex::new(0.0, 0.0); taps];
    for (bin, slot) in log_magnitude.iter_mut().enumerate().take(half + 1) {
        let frequency_hz = bin as f64 * sample_rate / taps as f64;
        slot.re = gain_at(frequencies_hz, gains_db, frequency_hz) * ln_db;
    }
    for bin in 1..half {
        log_magnitude[taps - bin] = log_magnitude[bin];
    }

    let mut planner = FftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(taps);
    let inverse = planner.plan_fft_inverse(taps);
    let scale = 1.0 / taps as f64;

    // Real cepstrum of the log magnitude.
    inverse.process(&mut log_magnitude);

    // Minimum-phase cepstrum: keep the causal half, double the positive quefrencies.
    let mut cepstrum: Vec<Complex<f64>> = log_magnitude
        .iter()
        .enumerate()
        .map(|(bin, value)| {
            let factor = if bin == 0 || bin == half {
                1.0
            } else if bin < half {
                2.0
            } else {
                0.0
            };
            Complex::new(value.re * scale * factor, 0.0)
        })
        .collect();

    forward.process(&mut cepstrum);
    for value in &mut cepstrum {
        *value = value.exp();
    }
    inverse.process(&mut cepstrum);

    let coefficients: Vec<f64> = cepstrum.iter().map(|value| value.re * scale).collect();
    if let Some((index, _)) = coefficients
        .iter()
        .enumerate()
        .find(|(_, value)| !value.is_finite())
    {
        return Err(FirError::NonFiniteCoefficient { index });
    }
    Ok(coefficients)
}

/// Evaluates the magnitude response of `fir` in decibels at each frequency.
pub fn magnitude_response_db(fir: &[f64], sample_rate_hz: f64, frequencies_hz: &[f64]) -> Vec<f64> {
    debug_assert!(sample_rate_hz > 0.0);
    frequencies_hz
        .iter()
        .map(|&frequency_hz| {
            let omega = -std::f64::consts::TAU * frequency_hz / sample_rate_hz;
            let (sin, cos) = omega.sin_cos();
            let step = Complex::new(cos, sin);
            let mut power = Complex::new(1.0, 0.0);
            let mut response = Complex::new(0.0, 0.0);
            for &coefficient in fir {
                response += power * coefficient;
                power *= step;
            }
            let magnitude = response.norm().max(1.0e-30);
            20.0 * magnitude.log10()
        })
        .collect()
}

fn validate_inputs(
    frequencies_hz: &[f64],
    gains_db: &[f64],
    sample_rate_hz: u32,
    taps: usize,
) -> Result<(), FirError> {
    if frequencies_hz.len() != gains_db.len() {
        return Err(FirError::CurveLengthMismatch {
            frequencies: frequencies_hz.len(),
            gains: gains_db.len(),
        });
    }
    if frequencies_hz.is_empty() {
        return Err(FirError::EmptyCurve);
    }
    for (index, (&frequency_hz, &gain_db)) in frequencies_hz.iter().zip(gains_db).enumerate() {
        if !frequency_hz.is_finite() || !gain_db.is_finite() {
            return Err(FirError::NonFiniteCurve { index });
        }
        if frequency_hz <= 0.0 {
            return Err(FirError::InvalidFrequency { index });
        }
        if index > 0 && frequency_hz <= frequencies_hz[index - 1] {
            return Err(FirError::NotIncreasing { index });
        }
    }
    if taps < 16 || !taps.is_multiple_of(2) {
        return Err(FirError::InvalidTapCount(taps));
    }
    if sample_rate_hz == 0 {
        return Err(FirError::InvalidSampleRate(sample_rate_hz));
    }
    Ok(())
}

fn gain_at(frequencies_hz: &[f64], gains_db: &[f64], frequency_hz: f64) -> f64 {
    if frequency_hz <= frequencies_hz[0] {
        return gains_db[0];
    }
    let last = frequencies_hz.len() - 1;
    if frequency_hz >= frequencies_hz[last] {
        return gains_db[last];
    }
    let upper = frequencies_hz.partition_point(|&value| value <= frequency_hz);
    let lower = upper - 1;
    let position = (frequency_hz.ln() - frequencies_hz[lower].ln())
        / (frequencies_hz[upper].ln() - frequencies_hz[lower].ln());
    gains_db[lower] + position * (gains_db[upper] - gains_db[lower])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_grid(min_hz: f64, max_hz: f64, points: usize) -> Vec<f64> {
        let ratio = max_hz / min_hz;
        (0..points)
            .map(|index| min_hz * ratio.powf(index as f64 / (points - 1) as f64))
            .collect()
    }

    #[test]
    fn flat_target_gives_unit_impulse() {
        let coefficients = design_minimum_phase_fir(&[20.0, 20_000.0], &[0.0, 0.0], 48_000, 2048)
            .expect("design must succeed");
        assert_eq!(coefficients.len(), 2048);
        assert!(
            (coefficients[0] - 1.0).abs() < 1.0e-9,
            "h[0] = {}",
            coefficients[0]
        );
        let tail = coefficients[1..]
            .iter()
            .map(|value| value.abs())
            .fold(0.0, f64::max);
        assert!(tail < 1.0e-9, "tail = {tail}");
    }

    #[test]
    fn smooth_shelf_is_reproduced() {
        let frequencies = log_grid(20.0, 20_000.0, 480);
        let gains_db: Vec<f64> = frequencies
            .iter()
            .map(|&frequency_hz| {
                let x = (frequency_hz / 1_000.0).log2() / 0.5;
                3.0 * (x.tanh() + 1.0)
            })
            .collect();
        let coefficients = design_minimum_phase_fir(&frequencies, &gains_db, 48_000, 2048)
            .expect("design must succeed");
        let probes = [100.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 10_000.0];
        let response = magnitude_response_db(&coefficients, 48_000.0, &probes);
        for (&frequency_hz, measured_db) in probes.iter().zip(response.iter()) {
            let expected_db = gain_at(&frequencies, &gains_db, frequency_hz);
            assert!(
                (measured_db - expected_db).abs() < 1.0,
                "{frequency_hz} Hz: measured {measured_db:.2} dB, expected {expected_db:.2} dB"
            );
        }
    }

    #[test]
    fn log_slope_is_reproduced() {
        let frequencies = log_grid(20.0, 20_000.0, 480);
        let gains_db: Vec<f64> = frequencies
            .iter()
            .map(|&frequency_hz| 1.5 * (frequency_hz / 1_000.0).log2())
            .collect();
        let coefficients = design_minimum_phase_fir(&frequencies, &gains_db, 48_000, 2048)
            .expect("design must succeed");
        let probes = [100.0, 250.0, 1_000.0, 4_000.0, 10_000.0];
        let response = magnitude_response_db(&coefficients, 48_000.0, &probes);
        for (&frequency_hz, measured_db) in probes.iter().zip(response.iter()) {
            let expected_db = gain_at(&frequencies, &gains_db, frequency_hz);
            assert!(
                (measured_db - expected_db).abs() < 1.0,
                "{frequency_hz} Hz: measured {measured_db:.2} dB, expected {expected_db:.2} dB"
            );
        }
    }

    #[test]
    fn unit_impulse_response_is_flat() {
        let mut fir = vec![0.0; 64];
        fir[0] = 1.0;
        let response = magnitude_response_db(&fir, 48_000.0, &[100.0, 1_000.0, 10_000.0]);
        for value in response {
            assert!(value.abs() < 1.0e-9, "response {value} dB");
        }
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert_eq!(
            design_minimum_phase_fir(&[], &[], 48_000, 2048),
            Err(FirError::EmptyCurve)
        );
        assert_eq!(
            design_minimum_phase_fir(&[20.0, 100.0], &[0.0], 48_000, 2048),
            Err(FirError::CurveLengthMismatch {
                frequencies: 2,
                gains: 1
            })
        );
        assert_eq!(
            design_minimum_phase_fir(&[20.0, 100.0], &[0.0, 0.0], 0, 2048),
            Err(FirError::InvalidSampleRate(0))
        );
        assert_eq!(
            design_minimum_phase_fir(&[20.0, 100.0], &[0.0, 0.0], 48_000, 15),
            Err(FirError::InvalidTapCount(15))
        );
        assert_eq!(
            design_minimum_phase_fir(&[100.0, 20.0], &[0.0, 0.0], 48_000, 2048),
            Err(FirError::NotIncreasing { index: 1 })
        );
        assert_eq!(
            design_minimum_phase_fir(&[0.0, 100.0], &[0.0, 0.0], 48_000, 2048),
            Err(FirError::InvalidFrequency { index: 0 })
        );
        assert_eq!(
            design_minimum_phase_fir(&[20.0, 100.0], &[0.0, f64::NAN], 48_000, 2048),
            Err(FirError::NonFiniteCurve { index: 1 })
        );
    }
}

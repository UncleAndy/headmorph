use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

/// Target block size for the overlap-add transform.
const BLOCK_TARGET: usize = 16_384;

/// Convolves a signal with an FIR filter using FFT overlap-add.
///
/// The returned vector has length `signal.len() + fir.len() - 1`.
pub fn convolve(signal: &[f64], fir: &[f64]) -> Vec<f64> {
    if signal.is_empty() || fir.is_empty() {
        return Vec::new();
    }
    if fir.len() == 1 {
        return signal.iter().map(|&sample| sample * fir[0]).collect();
    }

    let fft_len = (BLOCK_TARGET + fir.len() - 1).next_power_of_two();
    let block_len = fft_len - fir.len() + 1;
    let mut planner = FftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(fft_len);
    let inverse = planner.plan_fft_inverse(fft_len);
    let scale = 1.0 / fft_len as f64;

    let mut fir_spectrum = vec![Complex::new(0.0, 0.0); fft_len];
    for (slot, &coefficient) in fir_spectrum.iter_mut().zip(fir.iter()) {
        slot.re = coefficient;
    }
    forward.process(&mut fir_spectrum);

    let mut output = vec![0.0; signal.len() + fir.len() - 1];
    let mut buffer = vec![Complex::new(0.0, 0.0); fft_len];
    for (block_index, chunk) in signal.chunks(block_len).enumerate() {
        for slot in &mut buffer {
            *slot = Complex::new(0.0, 0.0);
        }
        for (slot, &sample) in buffer.iter_mut().zip(chunk.iter()) {
            slot.re = sample;
        }
        forward.process(&mut buffer);
        for (value, &kernel) in buffer.iter_mut().zip(fir_spectrum.iter()) {
            *value *= kernel;
        }
        inverse.process(&mut buffer);
        let offset = block_index * block_len;
        let valid = chunk.len() + fir.len() - 1;
        for (index, value) in buffer.iter().take(valid).enumerate() {
            output[offset + index] += value.re * scale;
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(signal: &[f64], fir: &[f64]) -> Vec<f64> {
        if signal.is_empty() || fir.is_empty() {
            return Vec::new();
        }
        let mut output = vec![0.0; signal.len() + fir.len() - 1];
        for (index, &sample) in signal.iter().enumerate() {
            for (tap, &coefficient) in fir.iter().enumerate() {
                output[index + tap] += sample * coefficient;
            }
        }
        output
    }

    #[test]
    fn matches_direct_convolution_across_blocks() {
        let signal: Vec<f64> = (0..50_000)
            .map(|index| (((index * 37) % 101) as f64 - 50.0) / 50.0)
            .collect();
        let fir = [0.25, -0.5, 0.75, 0.125];
        let expected = direct(&signal, &fir);
        let actual = convolve(&signal, &fir);
        assert_eq!(actual.len(), expected.len());
        let max_error = actual
            .iter()
            .zip(expected.iter())
            .map(|(left, right)| (left - right).abs())
            .fold(0.0, f64::max);
        assert!(max_error < 1.0e-9, "max error {max_error}");
    }

    #[test]
    fn handles_empty_and_single_tap() {
        assert!(convolve(&[], &[1.0]).is_empty());
        assert!(convolve(&[1.0, 2.0], &[]).is_empty());
        assert_eq!(convolve(&[1.0, -2.0], &[0.5]), vec![0.5, -1.0]);
    }
}

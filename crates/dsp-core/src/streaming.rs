use std::fmt;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Default internal block size; the processing latency equals this many samples.
pub const DEFAULT_BLOCK_LEN: usize = 256;

/// Error returned when a streaming convolver cannot be created or used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamingError {
    /// The coefficient slice is empty.
    EmptyFilter,
    /// A coefficient is NaN or infinite.
    NonFiniteCoefficient { index: usize },
    /// The block length is zero.
    ZeroBlockLength,
    /// The FFT length would overflow `usize`.
    TransformTooLarge,
    /// `input.len()` and `output.len()` differ.
    LengthMismatch { input: usize, output: usize },
    /// The flush buffer is smaller than the required tail length.
    OutputTooSmall { needed: usize, provided: usize },
}

impl fmt::Display for StreamingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFilter => write!(formatter, "filter has no coefficients"),
            Self::NonFiniteCoefficient { index } => {
                write!(
                    formatter,
                    "filter coefficient at index {index} is not finite"
                )
            }
            Self::ZeroBlockLength => write!(formatter, "block length must be positive"),
            Self::TransformTooLarge => write!(
                formatter,
                "filter and block length are too large for an FFT"
            ),
            Self::LengthMismatch { input, output } => {
                write!(
                    formatter,
                    "input has {input} samples but output has {output}"
                )
            }
            Self::OutputTooSmall { needed, provided } => {
                write!(
                    formatter,
                    "flush needs {needed} samples but buffer has {provided}"
                )
            }
        }
    }
}

impl std::error::Error for StreamingError {}

/// Streaming FIR convolution with fixed block processing and no allocations on the audio path.
///
/// Input samples are accumulated into blocks of `block_len`; each block is convolved
/// with the FIR via FFT overlap-add. `process` accepts arbitrary chunk sizes and maps
/// the input stream to an output stream delayed by exactly `latency_samples()` samples:
/// the first `latency_samples()` outputs are zero, then the full linear convolution follows.
/// Call `flush` after the last input chunk to drain the remaining `latency + taps - 1`
/// samples; `flush` resets the convolver for a new stream.
pub struct StreamingConvolver {
    block_len: usize,
    taps: usize,
    fft_scale: f64,
    forward: Arc<dyn Fft<f64>>,
    inverse: Arc<dyn Fft<f64>>,
    kernel_spectrum: Vec<Complex<f64>>,
    forward_scratch: Vec<Complex<f64>>,
    inverse_scratch: Vec<Complex<f64>>,
    work: Vec<Complex<f64>>,
    input_block: Vec<f64>,
    filled: usize,
    overlap: Vec<f64>,
    pending_block: Vec<f64>,
    pending_index: usize,
    latency_remaining: usize,
}

impl StreamingConvolver {
    /// Creates a convolver with the default block size (256 samples, 5.33 ms at 48 kHz).
    pub fn new(coefficients: &[f64]) -> Result<Self, StreamingError> {
        Self::with_block_len(coefficients, DEFAULT_BLOCK_LEN)
    }

    /// Creates a convolver with an explicit internal block size; latency equals `block_len`.
    pub fn with_block_len(coefficients: &[f64], block_len: usize) -> Result<Self, StreamingError> {
        if coefficients.is_empty() {
            return Err(StreamingError::EmptyFilter);
        }
        if block_len == 0 {
            return Err(StreamingError::ZeroBlockLength);
        }
        for (index, &coefficient) in coefficients.iter().enumerate() {
            if !coefficient.is_finite() {
                return Err(StreamingError::NonFiniteCoefficient { index });
            }
        }
        let needed_len = block_len
            .checked_add(coefficients.len() - 1)
            .ok_or(StreamingError::TransformTooLarge)?;
        let fft_len = needed_len
            .checked_next_power_of_two()
            .ok_or(StreamingError::TransformTooLarge)?;

        let mut planner = FftPlanner::<f64>::new();
        let forward = planner.plan_fft_forward(fft_len);
        let inverse = planner.plan_fft_inverse(fft_len);

        let mut kernel_spectrum = vec![Complex::new(0.0, 0.0); fft_len];
        for (slot, &coefficient) in kernel_spectrum.iter_mut().zip(coefficients.iter()) {
            slot.re = coefficient;
        }
        forward.process(&mut kernel_spectrum);

        let forward_scratch = vec![Complex::new(0.0, 0.0); forward.get_inplace_scratch_len()];
        let inverse_scratch = vec![Complex::new(0.0, 0.0); inverse.get_inplace_scratch_len()];

        Ok(Self {
            block_len,
            taps: coefficients.len(),
            fft_scale: 1.0 / fft_len as f64,
            forward,
            inverse,
            kernel_spectrum,
            forward_scratch,
            inverse_scratch,
            work: vec![Complex::new(0.0, 0.0); fft_len],
            input_block: vec![0.0; block_len],
            filled: 0,
            overlap: vec![0.0; coefficients.len() - 1],
            pending_block: vec![0.0; block_len],
            pending_index: 0,
            latency_remaining: block_len,
        })
    }

    /// Processing latency in samples: output `n` equals the convolution at `n - latency`.
    pub fn latency_samples(&self) -> usize {
        self.block_len
    }

    /// Number of FIR coefficients.
    pub fn taps(&self) -> usize {
        self.taps
    }

    /// Clears all state; the convolver behaves as freshly constructed.
    pub fn reset(&mut self) {
        self.input_block.fill(0.0);
        self.overlap.fill(0.0);
        self.pending_block.fill(0.0);
        self.pending_index = 0;
        self.filled = 0;
        self.latency_remaining = self.block_len;
    }

    /// Processes one chunk; `input` and `output` must have the same length.
    ///
    /// The mapping is sample-accurate and independent of chunk boundaries.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<(), StreamingError> {
        if input.len() != output.len() {
            return Err(StreamingError::LengthMismatch {
                input: input.len(),
                output: output.len(),
            });
        }
        for (&sample, slot) in input.iter().zip(output.iter_mut()) {
            *slot = self.process_sample(sample);
        }
        Ok(())
    }

    /// Processes a single sample and returns the delayed output sample.
    pub fn process_sample(&mut self, input: f32) -> f32 {
        self.process_sample_f64(f64::from(input)) as f32
    }

    /// Drains the remaining `latency + taps - 1` samples with zero input and resets the state.
    ///
    /// Writes the drained samples into `output` and returns how many were written.
    pub fn flush(&mut self, output: &mut [f32]) -> Result<usize, StreamingError> {
        let needed = self.block_len + self.taps - 1;
        if output.len() < needed {
            return Err(StreamingError::OutputTooSmall {
                needed,
                provided: output.len(),
            });
        }
        for slot in output.iter_mut().take(needed) {
            *slot = self.process_sample_f64(0.0) as f32;
        }
        self.reset();
        Ok(needed)
    }

    fn process_sample_f64(&mut self, input: f64) -> f64 {
        let output = if self.latency_remaining > 0 {
            self.latency_remaining -= 1;
            0.0
        } else {
            debug_assert!(self.pending_index < self.block_len);
            let value = self.pending_block[self.pending_index];
            self.pending_index += 1;
            value
        };
        self.input_block[self.filled] = input;
        self.filled += 1;
        if self.filled == self.block_len {
            self.process_block();
            self.filled = 0;
        }
        output
    }

    fn process_block(&mut self) {
        for slot in &mut self.work {
            *slot = Complex::new(0.0, 0.0);
        }
        for (slot, &sample) in self.work.iter_mut().zip(self.input_block.iter()) {
            slot.re = sample;
        }
        self.forward
            .process_with_scratch(&mut self.work, &mut self.forward_scratch);
        for (value, &kernel) in self.work.iter_mut().zip(self.kernel_spectrum.iter()) {
            *value *= kernel;
        }
        self.inverse
            .process_with_scratch(&mut self.work, &mut self.inverse_scratch);

        let overlap_len = self.overlap.len();
        for (index, slot) in self.pending_block.iter_mut().enumerate() {
            let mut value = self.work[index].re * self.fft_scale;
            if index < overlap_len {
                value += self.overlap[index];
            }
            *slot = value;
        }
        // The new overlap is the future output relative to the end of this
        // block: the current block's convolution tail plus the old overlap
        // shifted left by `block_len`. A 2048-tap FIR spans more than one
        // 256-sample block, so overwriting without adding the shifted old
        // overlap drops earlier blocks' tails (audible 256-sample-period clicks).
        for index in 0..overlap_len {
            let current = self.work[self.block_len + index].re * self.fft_scale;
            let previous = if self.block_len + index < overlap_len {
                self.overlap[self.block_len + index]
            } else {
                0.0
            };
            self.overlap[index] = current + previous;
        }
        self.pending_index = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{convolve, design_minimum_phase_fir};

    fn test_fir() -> Vec<f64> {
        design_minimum_phase_fir(&[20.0, 1_000.0, 20_000.0], &[0.0, 0.0, 6.0], 48_000, 2048)
            .expect("test FIR must be designed")
    }

    #[test]
    fn chunked_processing_is_identical_and_matches_offline() {
        let fir = test_fir();
        let input: Vec<f32> = (0..5_000)
            .map(|index| {
                let t = index as f32 / 48_000.0;
                0.2 * (std::f32::consts::TAU * 440.0 * t).sin()
                    + 0.15 * (std::f32::consts::TAU * 3_000.0 * t).sin()
                    + 0.05 * (((index * 37) % 101) as f32 / 50.0 - 1.0)
            })
            .collect();

        let mut single = StreamingConvolver::new(&fir).expect("convolver must build");
        let mut single_output = vec![0.0_f32; input.len()];
        single
            .process(&input, &mut single_output)
            .expect("process must succeed");
        let mut tail = vec![0.0_f32; single.latency_samples() + fir.len() - 1];
        let written = single.flush(&mut tail).expect("flush must succeed");
        assert_eq!(written, tail.len());
        let mut single_stream = single_output.clone();
        single_stream.extend_from_slice(&tail);

        let input_f64: Vec<f64> = input.iter().map(|&sample| f64::from(sample)).collect();
        let offline = convolve(&input_f64, &fir);
        let mut expected = vec![0.0_f32; single.latency_samples()];
        expected.extend(offline.iter().map(|&value| value as f32));
        assert_eq!(single_stream.len(), expected.len());
        let max_error = single_stream
            .iter()
            .zip(expected.iter())
            .map(|(actual, reference)| (actual - reference).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_error < 1.0e-4, "max error {max_error}");

        for chunk_size in [256_usize, 512, 1_000, 137] {
            let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
            let mut chunked = Vec::with_capacity(input.len());
            for chunk in input.chunks(chunk_size) {
                let mut output = vec![0.0_f32; chunk.len()];
                convolver
                    .process(chunk, &mut output)
                    .expect("process must succeed");
                chunked.extend_from_slice(&output);
            }
            let mut chunk_tail = vec![0.0_f32; convolver.latency_samples() + fir.len() - 1];
            convolver
                .flush(&mut chunk_tail)
                .expect("flush must succeed");
            chunked.extend_from_slice(&chunk_tail);
            assert_eq!(chunked, single_stream, "chunk size {chunk_size} diverged");
        }
    }

    #[test]
    fn impulse_response_appears_after_constant_latency() {
        let fir = [0.5, 0.25, -0.125, 0.0625];
        let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
        assert_eq!(convolver.latency_samples(), DEFAULT_BLOCK_LEN);
        assert_eq!(convolver.taps(), fir.len());
        let mut input = vec![0.0_f32; 512];
        input[0] = 1.0;
        let mut output = vec![0.0_f32; input.len()];
        convolver
            .process(&input, &mut output)
            .expect("process must succeed");
        let mut tail = vec![0.0_f32; convolver.latency_samples() + fir.len() - 1];
        assert_eq!(
            convolver.flush(&mut tail).expect("flush must succeed"),
            tail.len()
        );
        let stream = [output, tail].concat();
        let latency = convolver.latency_samples();
        for &value in &stream[..latency] {
            assert_eq!(value, 0.0);
        }
        for (index, &coefficient) in fir.iter().enumerate() {
            assert!(
                (stream[latency + index] - coefficient as f32).abs() < 1.0e-6,
                "tap {index}"
            );
        }
        for &value in &stream[latency + fir.len()..] {
            assert!(value.abs() < 1.0e-6, "tail {value}");
        }
    }

    #[test]
    fn sine_stays_continuous_across_chunk_boundaries() {
        let fir = design_minimum_phase_fir(&[20.0, 20_000.0], &[0.0, 3.0], 48_000, 128)
            .expect("test FIR must be designed");
        let input: Vec<f32> = (0..4_800)
            .map(|index| 0.5 * (std::f32::consts::TAU * 1_000.0 * index as f32 / 48_000.0).sin())
            .collect();
        let mut reference = StreamingConvolver::new(&fir).expect("convolver must build");
        let mut reference_output = vec![0.0_f32; input.len()];
        reference
            .process(&input, &mut reference_output)
            .expect("process must succeed");
        for chunk_size in [256_usize, 512, 1_000] {
            let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
            let mut output = Vec::with_capacity(input.len());
            for chunk in input.chunks(chunk_size) {
                let mut chunk_output = vec![0.0_f32; chunk.len()];
                convolver
                    .process(chunk, &mut chunk_output)
                    .expect("process must succeed");
                output.extend_from_slice(&chunk_output);
            }
            assert_eq!(output, reference_output, "chunk size {chunk_size} diverged");
        }
        let max_step = reference_output
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0_f32, f32::max);
        for boundary in [256_usize, 512, 1_000] {
            let step = (reference_output[boundary] - reference_output[boundary - 1]).abs();
            assert!(
                step <= max_step + 1.0e-6,
                "boundary {boundary}: step {step}, max {max_step}"
            );
        }
    }

    #[test]
    fn non_finite_input_does_not_break_reset() {
        let fir = [0.5, 0.25, 0.125, 0.0625];
        let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
        let bad = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
            1.0e30_f32,
        ];
        let mut bad_output = vec![0.0_f32; bad.len()];
        convolver
            .process(&bad, &mut bad_output)
            .expect("non-finite input must not fail");
        convolver.reset();

        let signal: Vec<f32> = (0..600)
            .map(|index| (index as f32 * 0.01).sin() * 0.5)
            .collect();
        let mut after_reset = vec![0.0_f32; signal.len()];
        convolver
            .process(&signal, &mut after_reset)
            .expect("process must succeed");
        let mut fresh = StreamingConvolver::new(&fir).expect("convolver must build");
        let mut fresh_output = vec![0.0_f32; signal.len()];
        fresh
            .process(&signal, &mut fresh_output)
            .expect("process must succeed");
        assert_eq!(after_reset, fresh_output);

        let mut large = StreamingConvolver::new(&fir).expect("convolver must build");
        let big_input = vec![1.0e30_f32; 300];
        let mut big_output = vec![0.0_f32; big_input.len()];
        large
            .process(&big_input, &mut big_output)
            .expect("large input must not fail");
        assert!(
            big_output.iter().all(|value| value.is_finite()),
            "large finite input overflowed to non-finite"
        );
    }

    #[test]
    fn long_tail_from_earlier_blocks_survives_multiple_blocks() {
        // A long FIR spreads one block's contribution over several 256-sample
        // blocks. Overwriting the overlap without adding the shifted old overlap
        // drops earlier blocks' tails and produces periodic boundary clicks.
        let mut fir = vec![0.0; 2048];
        fir[0] = 0.5;
        fir[300] = 0.2;
        fir[700] = 0.15;
        fir[1_200] = 0.1;
        let input: Vec<f32> = (0..24_000)
            .map(|index| {
                let t = index as f32 / 48_000.0;
                0.25 * (std::f32::consts::TAU * 1_000.0 * t).sin()
            })
            .collect();
        let mut convolver = StreamingConvolver::new(&fir).expect("convolver must build");
        let mut streamed = Vec::with_capacity(input.len());
        for chunk in input.chunks(1_024) {
            let chunk_input = chunk.to_vec();
            let mut chunk_output = chunk.to_vec();
            convolver
                .process(&chunk_input, &mut chunk_output)
                .expect("process must succeed");
            streamed.extend_from_slice(&chunk_output);
        }
        let input64: Vec<f64> = input.iter().map(|&sample| f64::from(sample)).collect();
        let offline = convolve(&input64, &fir);
        let latency = convolver.latency_samples();
        let mut max_error = 0.0_f32;
        for (offset, sample) in streamed[latency + 4_096..].iter().enumerate() {
            let expected = offline[offset + 4_096] as f32;
            max_error = max_error.max((sample - expected).abs());
        }
        assert!(max_error < 1.0e-5, "max error {max_error}");
    }

    #[test]
    fn rejects_invalid_configuration_and_buffers() {
        assert_eq!(
            StreamingConvolver::new(&[]).err(),
            Some(StreamingError::EmptyFilter)
        );
        assert_eq!(
            StreamingConvolver::new(&[1.0, f64::NAN]).err(),
            Some(StreamingError::NonFiniteCoefficient { index: 1 })
        );
        assert_eq!(
            StreamingConvolver::with_block_len(&[1.0], 0).err(),
            Some(StreamingError::ZeroBlockLength)
        );
        let mut convolver = StreamingConvolver::new(&[0.5]).expect("convolver must build");
        let mut output = [0.0_f32; 2];
        assert_eq!(
            convolver.process(&[1.0_f32], &mut output).err(),
            Some(StreamingError::LengthMismatch {
                input: 1,
                output: 2
            })
        );
        let mut small = [0.0_f32; 4];
        assert_eq!(
            convolver.flush(&mut small).err(),
            Some(StreamingError::OutputTooSmall {
                needed: DEFAULT_BLOCK_LEN,
                provided: 4
            })
        );
    }
}

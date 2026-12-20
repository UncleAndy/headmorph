use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dsp_core::StreamingConvolver;

use crate::error::{AppError, AppResult};

/// Stereo correction processor: two streaming convolvers plus the profile preamp.
///
/// The processor expects interleaved stereo (`[L, R, L, R, ...]`) and works
/// in place; `process_in_place` never allocates.
pub struct StereoProcessor {
    left: StreamingConvolver,
    right: StreamingConvolver,
    preamp_gain: f32,
    bypass: Option<Arc<AtomicBool>>,
    bypassed: bool,
}

impl StereoProcessor {
    /// Creates a processor from FIR coefficients and the profile preamp in dB.
    pub fn new(coefficients: &[f64], preamp_db: f64) -> AppResult<Self> {
        if !preamp_db.is_finite() {
            return Err(AppError::new("profile preamp is not finite"));
        }
        let left = StreamingConvolver::new(coefficients)
            .map_err(|error| AppError::new(format!("left convolver: {error}")))?;
        let right = StreamingConvolver::new(coefficients)
            .map_err(|error| AppError::new(format!("right convolver: {error}")))?;
        let preamp_gain = 10.0_f64.powf(preamp_db / 20.0) as f32;
        Ok(Self {
            left,
            right,
            preamp_gain,
            bypass: None,
            bypassed: false,
        })
    }

    /// Creates a processor whose convolution can be bypassed at runtime.
    pub fn with_bypass(
        coefficients: &[f64],
        preamp_db: f64,
        bypass: Arc<AtomicBool>,
    ) -> AppResult<Self> {
        let mut processor = Self::new(coefficients, preamp_db)?;
        processor.bypass = Some(bypass);
        Ok(processor)
    }

    /// Processing latency of the filter in frames.
    pub fn latency_samples(&self) -> usize {
        self.left.latency_samples()
    }

    /// Clears both convolvers; the processor behaves as freshly created.
    pub fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }

    /// Processes interleaved stereo samples in place.
    pub fn process_in_place(&mut self, buffer: &mut [f32]) -> AppResult<()> {
        if !buffer.len().is_multiple_of(2) {
            return Err(AppError::new("stereo buffer length must be even"));
        }
        let bypassed = self
            .bypass
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed));
        if bypassed {
            if !self.bypassed {
                self.left.reset();
                self.right.reset();
                self.bypassed = true;
            }
            // Bypass skips the FIR but keeps the profile preamp so enabling or
            // disabling correction does not jump in loudness.
            for sample in buffer.iter_mut() {
                *sample *= self.preamp_gain;
            }
            return Ok(());
        }
        if self.bypassed {
            self.left.reset();
            self.right.reset();
            self.bypassed = false;
        }
        for frame in buffer.chunks_exact_mut(2) {
            let left = self.left.process_sample(frame[0]);
            let right = self.right.process_sample(frame[1]);
            frame[0] = left * self.preamp_gain;
            frame[1] = right * self.preamp_gain;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::SampleRing;
    use dsp_core::convolve;

    const FIR: [f64; 6] = [0.5, 0.25, -0.125, 0.0625, 0.03125, -0.015625];
    const PREAMP_DB: f64 = -1.0;

    fn stereo_input(frames: usize) -> Vec<f32> {
        let mut input = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            let t = frame as f32 / 48_000.0;
            let left = 0.4 * (std::f32::consts::TAU * 440.0 * t).sin()
                + 0.1 * (std::f32::consts::TAU * 2_000.0 * t).sin();
            let right = 0.35 * (std::f32::consts::TAU * 660.0 * t).cos();
            input.push(left);
            input.push(right);
        }
        input
    }

    fn expected_channel(input: &[f32], channel: usize) -> Vec<f32> {
        let samples: Vec<f64> = input
            .iter()
            .skip(channel)
            .step_by(2)
            .map(|&sample| f64::from(sample))
            .collect();
        let gain = 10.0_f64.powf(PREAMP_DB / 20.0);
        convolve(&samples, &FIR)
            .into_iter()
            .map(|value| (value * gain) as f32)
            .collect()
    }

    #[test]
    fn test_channels_match_offline_convolution() {
        let input = stereo_input(1_200);
        let mut processor = StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        let latency = processor.latency_samples();
        let mut output = input.clone();
        processor
            .process_in_place(&mut output)
            .expect("processing must succeed");

        let expected_left = expected_channel(&input, 0);
        let expected_right = expected_channel(&input, 1);
        let compared_frames = 1_200 - latency;
        for frame in 0..compared_frames {
            let left = output[(latency + frame) * 2];
            let right = output[(latency + frame) * 2 + 1];
            assert!(
                (left - expected_left[frame]).abs() < 1.0e-4,
                "left frame {frame}: {left} vs {}",
                expected_left[frame]
            );
            assert!(
                (right - expected_right[frame]).abs() < 1.0e-4,
                "right frame {frame}: {right} vs {}",
                expected_right[frame]
            );
        }
    }

    #[test]
    fn chunk_size_does_not_change_the_result() {
        let input = stereo_input(1_200);
        let mut single_processor =
            StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        let mut single = input.clone();
        single_processor
            .process_in_place(&mut single)
            .expect("processing must succeed");

        for chunk_frames in [256_usize, 512, 1_000, 137] {
            let mut processor =
                StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
            let mut chunked = Vec::with_capacity(input.len());
            for chunk in input.chunks(chunk_frames * 2) {
                let mut buffer = chunk.to_vec();
                processor
                    .process_in_place(&mut buffer)
                    .expect("processing must succeed");
                chunked.extend_from_slice(&buffer);
            }
            assert_eq!(chunked, single, "chunk size {chunk_frames} diverged");
        }
    }

    #[test]
    fn test_channels_flow_through_ring_and_processor() {
        let input = stereo_input(1_200);
        let ring = SampleRing::new(16_384).expect("ring must build");
        assert_eq!(ring.push(&input), input.len());
        let mut processor = StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        let mut streamed = Vec::with_capacity(input.len());
        let mut block = [0.0_f32; 512];
        loop {
            let read = ring.pop(&mut block);
            if read == 0 {
                break;
            }
            let mut buffer = block[..read].to_vec();
            processor
                .process_in_place(&mut buffer)
                .expect("processing must succeed");
            streamed.extend_from_slice(&buffer);
        }
        let mut direct = input.clone();
        let mut direct_processor =
            StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        direct_processor
            .process_in_place(&mut direct)
            .expect("processing must succeed");
        assert_eq!(streamed, direct);
    }

    #[test]
    fn bypass_applies_profile_preamp_without_fir() {
        let bypass = Arc::new(AtomicBool::new(true));
        let mut processor =
            StereoProcessor::with_bypass(&FIR, PREAMP_DB, bypass.clone()).expect("processor");
        let input = stereo_input(512);
        let gain = 10.0_f32.powf(PREAMP_DB as f32 / 20.0);
        let mut output = input.clone();
        processor
            .process_in_place(&mut output)
            .expect("processing must succeed");
        for (produced, original) in output.iter().zip(input.iter()) {
            assert!(
                (produced - original * gain).abs() < 1.0e-6,
                "bypass must only apply the preamp: {produced} vs {}",
                original * gain
            );
        }
        bypass.store(false, Ordering::Relaxed);
        let mut corrected = input.clone();
        processor
            .process_in_place(&mut corrected)
            .expect("processing must succeed");
        assert_ne!(corrected, output);
    }

    #[test]
    fn reset_clears_processor_state() {
        let input = stereo_input(600);
        let mut processor = StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        let mut warmup = input.clone();
        processor
            .process_in_place(&mut warmup)
            .expect("processing must succeed");
        processor.reset();

        let mut after_reset = input.clone();
        processor
            .process_in_place(&mut after_reset)
            .expect("processing must succeed");
        let mut fresh = StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        let mut fresh_output = input.clone();
        fresh
            .process_in_place(&mut fresh_output)
            .expect("processing must succeed");
        assert_eq!(after_reset, fresh_output);
    }

    #[test]
    fn rejects_odd_buffers_and_bad_preamp() {
        let mut processor = StereoProcessor::new(&FIR, PREAMP_DB).expect("processor must build");
        assert!(processor.process_in_place(&mut [0.0; 3]).is_err());
        assert!(StereoProcessor::new(&FIR, f64::NAN).is_err());
    }
}

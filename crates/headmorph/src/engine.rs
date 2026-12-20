use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, Host, Stream};

use crate::config::AppConfig;
use crate::devices::{
    audio_host, enumerate_devices, find_physical_output_by_id, physical_outputs, select_config,
};
use crate::error::{AppError, AppResult};
use crate::processor::StereoProcessor;
use crate::ring::SampleRing;
use crate::state::{AppState, StateEvent, StateMachine};
use crate::virtual_nodes::VirtualNodes;
#[cfg(target_os = "linux")]
use crate::virtual_nodes::{SINK_NAME, SOURCE_NAME};
use crate::{CHANNELS, SAMPLE_RATE_HZ};

/// Capacity of the capture-to-playback ring in samples (32 768 samples = 8192 stereo frames).
const RING_CAPACITY_SAMPLES: usize = 32_768;

/// Runtime counters of the audio pipeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineStats {
    /// Capture callbacks received.
    pub input_callbacks: u64,
    /// Stereo frames captured.
    pub input_frames: u64,
    /// Playback callbacks received.
    pub output_callbacks: u64,
    /// Stereo frames written to the output.
    pub output_frames: u64,
    /// Playback callbacks that ran short of captured samples.
    pub underruns: u64,
    /// Samples of silence inserted because of underruns.
    pub underrun_samples: u64,
    /// Captured samples dropped because the ring was full.
    pub dropped_samples: u64,
    /// Xruns reported by cpal.
    pub xruns: u64,
}

#[derive(Default)]
struct SharedStats {
    input_callbacks: AtomicU64,
    input_frames: AtomicU64,
    output_callbacks: AtomicU64,
    output_frames: AtomicU64,
    underruns: AtomicU64,
    underrun_samples: AtomicU64,
    dropped_samples: AtomicU64,
    xruns: AtomicU64,
}

impl SharedStats {
    fn snapshot(&self) -> EngineStats {
        EngineStats {
            input_callbacks: self.input_callbacks.load(Ordering::Relaxed),
            input_frames: self.input_frames.load(Ordering::Relaxed),
            output_callbacks: self.output_callbacks.load(Ordering::Relaxed),
            output_frames: self.output_frames.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            underrun_samples: self.underrun_samples.load(Ordering::Relaxed),
            dropped_samples: self.dropped_samples.load(Ordering::Relaxed),
            xruns: self.xruns.load(Ordering::Relaxed),
        }
    }
}

struct SharedState {
    failed: AtomicBool,
    message: Mutex<Option<String>>,
    stats: SharedStats,
}

impl SharedState {
    fn new() -> Self {
        Self {
            failed: AtomicBool::new(false),
            message: Mutex::new(None),
            stats: SharedStats::default(),
        }
    }

    fn fail(&self, message: String) {
        if !self.failed.swap(true, Ordering::AcqRel) {
            let mut slot = self
                .message
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(message);
        }
    }

    fn failure(&self) -> Option<String> {
        if self.failed.load(Ordering::Acquire) {
            self.message
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        } else {
            None
        }
    }

    fn stats(&self) -> EngineStats {
        self.stats.snapshot()
    }
}

/// Feeds one capture callback block (interleaved stereo f32) into the pipeline ring.
///
/// Samples that do not fit into a full ring are dropped and counted; the capture
/// path never blocks or allocates. Called by the cpal input callback and by the
/// no-hardware pipeline tests.
fn capture_block(ring: &SampleRing, shared: &SharedState, data: &[f32]) {
    let channels = usize::from(CHANNELS);
    let pushed = ring.push(data);
    let dropped = data.len() - pushed;
    if dropped > 0 {
        shared
            .stats
            .dropped_samples
            .fetch_add(dropped as u64, Ordering::Relaxed);
    }
    shared
        .stats
        .input_frames
        .fetch_add((data.len() / channels) as u64, Ordering::Relaxed);
    shared.stats.input_callbacks.fetch_add(1, Ordering::Relaxed);
}

/// Fills one playback callback block from the pipeline ring and runs the FIR processor.
///
/// A short ring yields silence for the missing samples (counted as underrun);
/// a processor error silences the whole block and records the first failure.
/// Called by the cpal output callback and by the no-hardware pipeline tests.
fn playback_block(
    ring: &SampleRing,
    processor: &mut StereoProcessor,
    shared: &SharedState,
    data: &mut [f32],
) {
    let channels = usize::from(CHANNELS);
    let filled = ring.pop(data);
    if filled < data.len() {
        data[filled..].fill(0.0);
        shared.stats.underruns.fetch_add(1, Ordering::Relaxed);
        shared
            .stats
            .underrun_samples
            .fetch_add((data.len() - filled) as u64, Ordering::Relaxed);
    }
    if let Err(error) = processor.process_in_place(data) {
        shared.fail(format!("processor error: {error}"));
        data.fill(0.0);
    }
    shared
        .stats
        .output_frames
        .fetch_add((data.len() / channels) as u64, Ordering::Relaxed);
    shared
        .stats
        .output_callbacks
        .fetch_add(1, Ordering::Relaxed);
}

/// Active audio pipeline: virtual nodes, cpal capture/playback streams and the FIR processor.
pub struct Engine {
    nodes: VirtualNodes,
    _host: Host,
    input_stream: Option<Stream>,
    output_stream: Option<Stream>,
    shared: Arc<SharedState>,
    shutting_down: Arc<AtomicBool>,
    state: StateMachine,
    output_id: String,
    output_description: String,
    latency_samples: usize,
    saved_output: Option<(String, f32)>,
    bypass: Arc<AtomicBool>,
}

impl Engine {
    /// Creates the virtual nodes and cpal host while leaving playback idle.
    ///
    /// Virtual nodes live for the whole lifetime of the engine, so the sink stays
    /// available to the system between Stop and Start.
    pub fn new(config: &AppConfig) -> AppResult<Self> {
        let nodes = VirtualNodes::create()?;
        let host = audio_host()?;
        let mut engine = Self {
            nodes,
            _host: host,
            input_stream: None,
            output_stream: None,
            shared: Arc::new(SharedState::new()),
            shutting_down: Arc::new(AtomicBool::new(true)),
            state: StateMachine::new(),
            output_id: String::new(),
            output_description: String::new(),
            latency_samples: 0,
            saved_output: None,
            bypass: Arc::new(AtomicBool::new(true)),
        };
        if let Err(error) = engine.remember_output_volume(config) {
            eprintln!("warning: failed to remember output volume: {error}");
        }
        if let Err(error) = engine.start_passthrough(config) {
            eprintln!("warning: failed to start passthrough: {error}");
        }
        Ok(engine)
    }

    /// Node id of a physical output by its PipeWire node name.
    #[cfg(target_os = "linux")]
    pub fn output_node_id(&self, name: &str) -> AppResult<Option<u32>> {
        let nodes = self.nodes.collect_nodes()?;
        Ok(nodes
            .iter()
            .find(|node| {
                node.name == name && node.media_class == "Audio/Sink" && node.has_device_id
            })
            .map(|node| node.id))
    }

    #[cfg(target_os = "linux")]
    fn wpctl(&self, args: &[String]) -> AppResult<String> {
        crate::volume::run_wpctl_with_pump(args, || self.nodes.pump(Duration::from_millis(10)))
    }

    /// Remembers the current physical output volume for restoration on exit.
    ///
    /// Does not change any volume: all in-session adjustment happens through
    /// the volume window, and the remembered level is used only on exit.
    pub fn remember_output_volume(&mut self, config: &AppConfig) -> AppResult<()> {
        #[cfg(target_os = "linux")]
        {
            if config.output.trim().is_empty() {
                return Ok(());
            }
            let Some(node_id) = self.output_node_id(&config.output)? else {
                return Ok(());
            };
            let output = self.wpctl(&["get-volume".to_string(), node_id.to_string()])?;
            let volume = crate::volume::parse_wpctl_volume(&output)?;
            self.saved_output = Some((config.output.clone(), volume));
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = config;
            Ok(())
        }
    }

    /// Current linear volume of a physical output (`None` when unavailable).
    pub fn output_volume(&self, output_id: &str) -> AppResult<Option<f32>> {
        #[cfg(target_os = "linux")]
        {
            let Some(node_id) = self.output_node_id(output_id)? else {
                return Ok(None);
            };
            let output = self.wpctl(&["get-volume".to_string(), node_id.to_string()])?;
            Ok(Some(crate::volume::parse_wpctl_volume(&output)?))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = output_id;
            Ok(None)
        }
    }

    /// Sets the physical output volume from the settings window (0.0..=1.0).
    pub fn set_output_volume(&self, output_id: &str, volume: f32) -> AppResult<()> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(AppError::new(format!(
                "output volume {volume} is outside 0.0..=1.0"
            )));
        }
        #[cfg(target_os = "linux")]
        {
            let Some(node_id) = self.output_node_id(output_id)? else {
                return Err(AppError::new(format!(
                    "selected physical output '{output_id}' is not available"
                )));
            };
            self.wpctl(&[
                "set-volume".to_string(),
                node_id.to_string(),
                format!("{volume:.4}"),
            ])?;
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = output_id;
            Err(AppError::new(format!(
                "output volume control is not implemented on {}; use the system mixer",
                std::env::consts::OS
            )))
        }
    }

    /// Restores the remembered volume to the physical output (idempotent, exit only).
    pub fn restore_output_volume(&mut self) -> AppResult<()> {
        #[cfg(target_os = "linux")]
        {
            let Some((output_name, volume)) = self.saved_output.take() else {
                return Ok(());
            };
            if let Some(node_id) = self.output_node_id(&output_name)? {
                self.wpctl(&[
                    "set-volume".to_string(),
                    node_id.to_string(),
                    format!("{volume:.6}"),
                ])?;
            }
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.saved_output = None;
            Ok(())
        }
    }

    /// Enables correction on the selected physical output (state must be Idle).
    pub fn start(&mut self, config: &AppConfig, profile: &profile::Profile) -> AppResult<()> {
        config.validate_for_run()?;
        if !matches!(self.state.state(), AppState::Idle) {
            return Err(AppError::new("cannot start correction outside idle state"));
        }
        self.bypass.store(false, Ordering::Relaxed);
        self.build_streams(config, Some(profile), 0.0)?;
        self.state
            .apply(StateEvent::Start)
            .map_err(|error| AppError::new(error.to_string()))?;
        Ok(())
    }

    /// Starts or restarts unprocessed passthrough on the selected physical output.
    pub fn start_passthrough(&mut self, config: &AppConfig) -> AppResult<()> {
        if !matches!(self.state.state(), AppState::Idle) {
            return Err(AppError::new("cannot start passthrough outside idle state"));
        }
        if config.output.trim().is_empty() {
            return Ok(());
        }
        let preamp_db = match crate::models::resolve_profile(config) {
            Ok(profile) => profile.filter.preamp_db,
            Err(_) => 0.0,
        };
        self.bypass.store(true, Ordering::Relaxed);
        self.build_streams(config, None, preamp_db)
    }

    fn build_streams(
        &mut self,
        config: &AppConfig,
        profile: Option<&profile::Profile>,
        passthrough_preamp_db: f64,
    ) -> AppResult<()> {
        if let Some(profile) = profile
            && profile.sample_rate_hz != SAMPLE_RATE_HZ
        {
            return Err(AppError::new(format!(
                "profile sample rate {} Hz is not {SAMPLE_RATE_HZ} Hz",
                profile.sample_rate_hz
            )));
        }
        self.stop_streams();
        let registry_nodes = self.nodes.collect_nodes()?;
        // cpal's PipeWire Host snapshots devices (including their object serials)
        // at construction; recreate it so a reconnected output gets a fresh target.
        let host = audio_host()?;
        let entries = enumerate_devices(&host, &registry_nodes)?;
        let output_entry =
            find_physical_output_by_id(&entries, &config.output).ok_or_else(|| {
                AppError::new(format!(
                    "selected physical output '{}' is not available",
                    config.output
                ))
            })?;

        #[cfg(target_os = "linux")]
        let source_device = {
            let source_entry = entries
                .iter()
                .find(|entry| entry.id == SOURCE_NAME)
                .ok_or_else(|| AppError::new("virtual source is missing from cpal devices"))?;
            let sink_entry = entries
                .iter()
                .find(|entry| entry.id == SINK_NAME)
                .ok_or_else(|| AppError::new("virtual sink is missing from cpal devices"))?;
            if !source_entry.supports_input
                || !crate::devices::is_own_virtual_node(source_entry, SOURCE_NAME, "Audio/Source")
            {
                return Err(AppError::new(
                    "virtual source is not an input Audio/Source node",
                ));
            }
            if !crate::devices::is_own_virtual_node(sink_entry, SINK_NAME, "Audio/Sink") {
                return Err(AppError::new(
                    "virtual sink is not a virtual Audio/Sink node",
                ));
            }
            source_entry.device.clone()
        };
        #[cfg(not(target_os = "linux"))]
        let source_device = {
            cpal::traits::HostTrait::default_input_device(&host).ok_or_else(|| {
                AppError::new(
                    "no default input device is available for capture; route system audio into a virtual audio cable installed as the default input",
                )
            })?
        };

        let input_config = select_config(&source_device, true, SAMPLE_RATE_HZ)?;
        let output_config = select_config(&output_entry.device, false, SAMPLE_RATE_HZ)?;

        let processor = match profile {
            Some(profile) => StereoProcessor::with_bypass(
                &profile.filter.coefficients,
                profile.filter.preamp_db,
                self.bypass.clone(),
            )?,
            None => {
                StereoProcessor::with_bypass(&[1.0], passthrough_preamp_db, self.bypass.clone())?
            }
        };
        let latency_samples = processor.latency_samples();
        let ring = Arc::new(SampleRing::new(RING_CAPACITY_SAMPLES)?);
        let shared = Arc::new(SharedState::new());
        let shutting_down = Arc::new(AtomicBool::new(false));
        let input_ring = ring.clone();
        let input_shared_data = shared.clone();
        let input_shared_error = shared.clone();
        let input_shutdown = shutting_down.clone();
        let input_stream = source_device
            .build_input_stream::<f32, _, _>(
                input_config,
                move |data: &[f32], _info| {
                    capture_block(&input_ring, &input_shared_data, data);
                },
                move |error| {
                    if input_shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    if error.kind() == ErrorKind::Xrun {
                        input_shared_error
                            .stats
                            .xruns
                            .fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                    input_shared_error.fail(format!("input stream error: {error}"));
                },
                Some(Duration::from_secs(2)),
            )
            .map_err(|error| AppError::new(format!("failed to build capture stream: {error}")))?;

        let output_ring = ring.clone();
        let output_shared_data = shared.clone();
        let output_shared_error = shared.clone();
        let output_shutdown = shutting_down.clone();
        let mut processor = processor;
        let output_stream = output_entry
            .device
            .build_output_stream::<f32, _, _>(
                output_config,
                move |data: &mut [f32], _info| {
                    playback_block(&output_ring, &mut processor, &output_shared_data, data);
                },
                move |error| {
                    if output_shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    if error.kind() == ErrorKind::Xrun {
                        output_shared_error
                            .stats
                            .xruns
                            .fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                    output_shared_error.fail(format!("output stream error: {error}"));
                },
                Some(Duration::from_secs(2)),
            )
            .map_err(|error| AppError::new(format!("failed to build output stream: {error}")))?;

        if let Err(error) = input_stream.play() {
            shutting_down.store(true, Ordering::Relaxed);
            return Err(AppError::new(format!(
                "failed to start capture stream: {error}"
            )));
        }
        if let Err(error) = output_stream.play() {
            shutting_down.store(true, Ordering::Relaxed);
            drop(input_stream);
            return Err(AppError::new(format!(
                "failed to start output stream: {error}"
            )));
        }

        self.input_stream = Some(input_stream);
        self.output_stream = Some(output_stream);
        self.shared = shared;
        self.shutting_down = shutting_down;
        self.output_id = output_entry.id.clone();
        self.output_description = output_entry.description.clone();
        self.latency_samples = latency_samples;
        self._host = host;
        Ok(())
    }

    /// Current application state.
    pub fn state(&self) -> &AppState {
        self.state.state()
    }

    /// Returns the failure message recorded by an audio callback, if any.
    pub fn failure(&self) -> Option<String> {
        self.shared.failure()
    }

    /// Snapshot of the runtime counters.
    pub fn stats(&self) -> EngineStats {
        self.shared.stats()
    }

    /// Id of the selected physical output.
    pub fn output_id(&self) -> &str {
        &self.output_id
    }

    /// Description of the selected physical output.
    pub fn output_description(&self) -> &str {
        &self.output_description
    }

    /// Processing latency of the FIR filter in frames.
    pub fn latency_samples(&self) -> usize {
        self.latency_samples
    }

    /// Processes PipeWire events for at most `timeout`.
    pub fn pump(&self, timeout: Duration) {
        self.nodes.pump(timeout);
    }

    /// Lists selectable physical outputs as (device id, description).
    pub fn available_outputs(&self) -> AppResult<Vec<(String, String)>> {
        let registry_nodes = self.nodes.collect_nodes()?;
        let host = audio_host()?;
        let entries = enumerate_devices(&host, &registry_nodes)?;
        Ok(physical_outputs(&entries)
            .into_iter()
            .map(|entry| (entry.id.clone(), entry.description.clone()))
            .collect())
    }

    /// True when the named physical output node is present.
    #[cfg(target_os = "linux")]
    pub fn output_available(&self, output_id: &str) -> AppResult<bool> {
        let nodes = self.nodes.collect_nodes()?;
        Ok(nodes.iter().any(|node| {
            node.name == output_id && node.media_class == "Audio/Sink" && node.has_device_id
        }))
    }

    /// True when the named physical output is still enumerated by cpal.
    #[cfg(not(target_os = "linux"))]
    pub fn output_available(&self, output_id: &str) -> AppResult<bool> {
        let host = audio_host()?;
        let entries = enumerate_devices(&host, &[])?;
        Ok(find_physical_output_by_id(&entries, output_id).is_some())
    }

    /// Checks that the selected physical output is still present in the PipeWire registry.
    pub fn check_output(&self) -> Option<String> {
        match self.output_available(&self.output_id) {
            Ok(true) => None,
            Ok(false) => Some(format!(
                "selected physical output '{}' is no longer available",
                self.output_id
            )),
            Err(error) => Some(format!("failed to verify selected output: {error}")),
        }
    }

    fn stop_streams(&mut self) {
        self.shutting_down.store(true, Ordering::Relaxed);
        self.output_stream.take();
        self.input_stream.take();
    }

    /// Turns correction off while keeping audio passthrough running.
    pub fn stop(&mut self) {
        self.bypass.store(true, Ordering::Relaxed);
        if matches!(self.state.state(), AppState::Running) {
            let _ = self.state.apply(StateEvent::Stop);
        }
    }

    /// Stops playback after a failure and moves the state machine to error.
    pub fn stop_with_error(&mut self, reason: &str) {
        self.stop_streams();
        if matches!(self.state.state(), AppState::Running | AppState::Idle) {
            let _ = self.state.apply(StateEvent::OutputLost(reason.to_string()));
        }
    }

    /// True while capture/playback streams are running (corrected or passthrough).
    pub fn is_streaming(&self) -> bool {
        self.input_stream.is_some() && self.output_stream.is_some()
    }

    /// Moves the state machine from error back to idle after the user changed a selection.
    pub fn clear_error(&mut self) {
        if matches!(self.state.state(), AppState::Error(_)) {
            let _ = self.state.apply(StateEvent::OutputSelected);
        }
    }

    /// Records a failed start attempt while keeping the virtual nodes alive.
    pub fn record_start_failure(&mut self, reason: &str) {
        if matches!(self.state.state(), AppState::Idle) {
            let _ = self
                .state
                .apply(StateEvent::StartFailed(reason.to_string()));
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Err(error) = self.restore_output_volume() {
            eprintln!("warning: failed to restore output volume: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_FIR: [f64; 6] = [0.5, 0.25, -0.125, 0.0625, 0.03125, -0.015625];
    const TEST_PREAMP_DB: f64 = -1.0;
    const TEST_RING_CAPACITY: usize = 32_768;

    fn test_signal(frames: usize) -> Vec<f32> {
        let mut input = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            let t = frame as f32 / SAMPLE_RATE_HZ as f32;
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
        let gain = 10.0_f64.powf(TEST_PREAMP_DB / 20.0);
        dsp_core::convolve(&samples, &TEST_FIR)
            .into_iter()
            .map(|value| (value * gain) as f32)
            .collect()
    }

    fn test_processor() -> StereoProcessor {
        StereoProcessor::new(&TEST_FIR, TEST_PREAMP_DB).expect("processor must build")
    }

    #[test]
    fn failure_state_keeps_the_first_message() {
        let shared = SharedState::new();
        assert!(shared.failure().is_none());
        shared.fail("output disappeared".to_string());
        shared.fail("second message".to_string());
        assert_eq!(shared.failure().as_deref(), Some("output disappeared"));
        let stats = shared.stats();
        assert_eq!(stats, EngineStats::default());
    }

    #[test]
    fn test_source_to_test_sink_passes_corrected_audio() {
        // No hardware: test buffers stand in for the cpal capture and playback callbacks.
        let frames = 3_840;
        let source_frames = 480;
        let sink_frames = 256;
        let input = test_signal(frames);
        let ring = SampleRing::new(TEST_RING_CAPACITY).expect("ring must build");
        let shared = SharedState::new();
        let mut processor = test_processor();
        let latency = processor.latency_samples();

        for block in input.chunks(source_frames * 2) {
            capture_block(&ring, &shared, block);
        }

        let mut output = Vec::with_capacity(input.len());
        let mut buffer = vec![0.0_f32; sink_frames * 2];
        while output.len() < input.len() {
            playback_block(&ring, &mut processor, &shared, &mut buffer);
            output.extend_from_slice(&buffer);
        }
        output.truncate(input.len());

        let expected_left = expected_channel(&input, 0);
        let expected_right = expected_channel(&input, 1);
        for frame in 0..(frames - latency) {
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

        let stats = shared.stats();
        assert!(shared.failure().is_none());
        assert_eq!(stats.input_callbacks, (frames / source_frames) as u64);
        assert_eq!(stats.input_frames, frames as u64);
        assert_eq!(stats.output_callbacks, (frames / sink_frames) as u64);
        assert_eq!(stats.output_frames, frames as u64);
        assert_eq!(stats.dropped_samples, 0);
        assert_eq!(stats.underruns, 0);
    }

    #[test]
    fn playback_before_capture_emits_silence_and_counts_underrun() {
        let ring = SampleRing::new(TEST_RING_CAPACITY).expect("ring must build");
        let shared = SharedState::new();
        let mut processor = test_processor();
        let mut buffer = [1.0_f32; 256];
        playback_block(&ring, &mut processor, &shared, &mut buffer);
        assert!(buffer.iter().all(|&sample| sample == 0.0));
        let stats = shared.stats();
        assert_eq!(stats.underruns, 1);
        assert_eq!(stats.underrun_samples, 256);
        assert_eq!(stats.output_frames, 128);

        // Once the source produces data, corrected audio appears after the fixed latency.
        let latency = processor.latency_samples();
        let input = test_signal(600);
        capture_block(&ring, &shared, &input);
        let mut output = vec![0.0_f32; 512 * 2];
        playback_block(&ring, &mut processor, &shared, &mut output);
        // Fixed convolver latency is 256 samples per channel (frames), counted
        // from the start of the stream, including the silent underrun block.
        let remaining_latency = latency;
        let expected_left = expected_channel(&input, 0);
        let expected_right = expected_channel(&input, 1);
        for frame in 0..(512 - remaining_latency) {
            let left = output[(remaining_latency + frame) * 2];
            let right = output[(remaining_latency + frame) * 2 + 1];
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
        let stats = shared.stats();
        assert_eq!(stats.underruns, 1);
        assert_eq!(stats.underrun_samples, 256);
    }

    #[test]
    fn full_ring_drops_capture_samples_and_counts_them() {
        let ring = SampleRing::new(16).expect("ring must build");
        let shared = SharedState::new();
        let data = [0.5_f32; 40];
        capture_block(&ring, &shared, &data);
        let stats = shared.stats();
        assert_eq!(stats.input_callbacks, 1);
        assert_eq!(stats.input_frames, 20);
        assert_eq!(stats.dropped_samples, 24);

        let mut processor = test_processor();
        let mut buffer = vec![0.0_f32; 40];
        playback_block(&ring, &mut processor, &shared, &mut buffer);
        let stats = shared.stats();
        assert_eq!(stats.output_callbacks, 1);
        assert_eq!(stats.underruns, 1);
        assert_eq!(stats.underrun_samples, 24);
    }

    #[test]
    fn playback_processor_error_is_recorded_and_silences_the_block() {
        let ring = SampleRing::new(TEST_RING_CAPACITY).expect("ring must build");
        let shared = SharedState::new();
        let mut processor = test_processor();
        let mut buffer = [0.75_f32; 3];
        playback_block(&ring, &mut processor, &shared, &mut buffer);
        assert_eq!(buffer, [0.0_f32; 3]);
        let failure = shared.failure().expect("failure must be recorded");
        assert!(failure.contains("processor error"), "unexpected: {failure}");
        shared.fail("later message".to_string());
        assert_eq!(shared.failure().as_deref(), Some(failure.as_str()));
    }
}

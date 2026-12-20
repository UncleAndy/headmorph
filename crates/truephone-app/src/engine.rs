use std::fs;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, Host, Stream};

use crate::config::AppConfig;
use crate::devices::{enumerate_devices, find_physical_output_by_id, pipewire_host, select_config};
use crate::error::{AppError, AppResult};
use crate::processor::StereoProcessor;
use crate::ring::SampleRing;
use crate::state::{AppState, StateEvent, StateMachine};
use crate::virtual_nodes::{SINK_NAME, SOURCE_NAME, VirtualNodes};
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
}

impl Engine {
    /// Creates the virtual nodes, validates the profile and output, and starts capture/playback.
    pub fn start(config: &AppConfig) -> AppResult<Self> {
        config.validate_for_run()?;
        let profile_text = fs::read_to_string(&config.profile).map_err(|error| {
            AppError::new(format!(
                "failed to read profile {}: {error}",
                config.profile
            ))
        })?;
        let profile = profile::Profile::from_toml_str(&profile_text).map_err(|error| {
            AppError::new(format!("invalid profile {}: {error}", config.profile))
        })?;
        if profile.sample_rate_hz != SAMPLE_RATE_HZ {
            return Err(AppError::new(format!(
                "profile sample rate {} Hz is not {SAMPLE_RATE_HZ} Hz",
                profile.sample_rate_hz
            )));
        }

        let nodes = VirtualNodes::create()?;
        let registry_nodes = nodes.collect_nodes()?;
        let host = pipewire_host()?;
        let entries = enumerate_devices(&host, &registry_nodes)?;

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

        let output_entry =
            find_physical_output_by_id(&entries, &config.output).ok_or_else(|| {
                AppError::new(format!(
                    "selected physical output '{}' is not available",
                    config.output
                ))
            })?;

        let input_config = select_config(&source_entry.device, true, SAMPLE_RATE_HZ)?;
        let output_config = select_config(&output_entry.device, false, SAMPLE_RATE_HZ)?;

        let processor =
            StereoProcessor::new(&profile.filter.coefficients, profile.filter.preamp_db)?;
        let latency_samples = processor.latency_samples();
        let ring = Arc::new(SampleRing::new(RING_CAPACITY_SAMPLES)?);
        let shared = Arc::new(SharedState::new());
        let shutting_down = Arc::new(AtomicBool::new(false));
        let channels = usize::from(CHANNELS);

        let input_ring = ring.clone();
        let input_shared_data = shared.clone();
        let input_shared_error = shared.clone();
        let input_shutdown = shutting_down.clone();
        let input_stream = source_entry
            .device
            .build_input_stream::<f32, _, _>(
                input_config,
                move |data: &[f32], _info| {
                    let pushed = input_ring.push(data);
                    let dropped = data.len() - pushed;
                    if dropped > 0 {
                        input_shared_data
                            .stats
                            .dropped_samples
                            .fetch_add(dropped as u64, Ordering::Relaxed);
                    }
                    input_shared_data
                        .stats
                        .input_frames
                        .fetch_add((data.len() / channels) as u64, Ordering::Relaxed);
                    input_shared_data
                        .stats
                        .input_callbacks
                        .fetch_add(1, Ordering::Relaxed);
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
        let output_channels = channels;
        let mut processor = processor;
        let output_stream = output_entry
            .device
            .build_output_stream::<f32, _, _>(
                output_config,
                move |data: &mut [f32], _info| {
                    let filled = output_ring.pop(data);
                    if filled < data.len() {
                        data[filled..].fill(0.0);
                        output_shared_data
                            .stats
                            .underruns
                            .fetch_add(1, Ordering::Relaxed);
                        output_shared_data
                            .stats
                            .underrun_samples
                            .fetch_add((data.len() - filled) as u64, Ordering::Relaxed);
                    }
                    if let Err(error) = processor.process_in_place(data) {
                        output_shared_data.fail(format!("processor error: {error}"));
                        data.fill(0.0);
                    }
                    output_shared_data
                        .stats
                        .output_frames
                        .fetch_add((data.len() / output_channels) as u64, Ordering::Relaxed);
                    output_shared_data
                        .stats
                        .output_callbacks
                        .fetch_add(1, Ordering::Relaxed);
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

        let mut state = StateMachine::new();
        state
            .apply(StateEvent::Start)
            .map_err(|error| AppError::new(error.to_string()))?;

        Ok(Self {
            nodes,
            _host: host,
            input_stream: Some(input_stream),
            output_stream: Some(output_stream),
            shared,
            shutting_down,
            state,
            output_id: output_entry.id.clone(),
            output_description: output_entry.description.clone(),
            latency_samples,
        })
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

    /// Checks that the selected physical output is still present in the PipeWire registry.
    pub fn check_output(&self) -> Option<String> {
        match self.nodes.collect_nodes() {
            Ok(nodes) => {
                let present = nodes.iter().any(|node| {
                    node.name == self.output_id
                        && node.media_class == "Audio/Sink"
                        && node.has_device_id
                });
                if present {
                    None
                } else {
                    Some(format!(
                        "selected physical output '{}' is no longer available",
                        self.output_id
                    ))
                }
            }
            Err(error) => Some(format!("failed to verify selected output: {error}")),
        }
    }

    fn stop_streams(&mut self) {
        self.shutting_down.store(true, Ordering::Relaxed);
        self.output_stream.take();
        self.input_stream.take();
    }

    /// Stops playback and returns the state machine to idle.
    pub fn stop(&mut self) {
        self.stop_streams();
        if matches!(self.state.state(), AppState::Running) {
            let _ = self.state.apply(StateEvent::Stop);
        }
    }

    /// Stops playback after a failure and moves the state machine to error.
    pub fn stop_with_error(&mut self, reason: &str) {
        self.stop_streams();
        if matches!(self.state.state(), AppState::Running) {
            let _ = self.state.apply(StateEvent::OutputLost(reason.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

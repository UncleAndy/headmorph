#[cfg(target_os = "linux")]
use cpal::HostId;
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{BufferSize, Device, Host, SampleFormat, StreamConfig, SupportedStreamConfig};

use crate::CHANNELS;
use crate::error::{AppError, AppResult};
use crate::virtual_nodes::{NodeInfo, SINK_NAME, SOURCE_NAME};

/// A cpal device together with its PipeWire registry metadata.
#[derive(Clone)]
pub struct DeviceEntry {
    /// cpal device handle.
    pub device: Device,
    /// cpal device id (the PipeWire `node.name`).
    pub id: String,
    /// Human-readable device description.
    pub description: String,
    /// Whether the device supports input streams.
    pub supports_input: bool,
    /// Whether the device supports output streams.
    pub supports_output: bool,
    /// Default input configuration, when input is supported.
    pub default_input: Option<SupportedStreamConfig>,
    /// Default output configuration, when output is supported.
    pub default_output: Option<SupportedStreamConfig>,
    /// Matching registry node, when the device came from the PipeWire registry.
    pub node: Option<NodeInfo>,
}

/// Opens the cpal host used by the current platform.
///
/// Linux uses cpal's PipeWire host so the app can address its virtual nodes by
/// PipeWire node name. Windows and macOS use cpal's native default host
/// (WASAPI/CoreAudio); the capture side reads the system default input, so an
/// external virtual audio cable (VB-Cable, BlackHole, Loopback) can feed it.
#[cfg(target_os = "linux")]
pub fn audio_host() -> AppResult<Host> {
    cpal::host_from_id(HostId::PipeWire)
        .map_err(|error| AppError::new(format!("cpal PipeWire host unavailable: {error}")))
}

/// Opens the platform's default cpal host.
#[cfg(not(target_os = "linux"))]
pub fn audio_host() -> AppResult<Host> {
    Ok(cpal::default_host())
}

/// Enumerates cpal devices and joins them with registry node information.
pub fn enumerate_devices(host: &Host, registry_nodes: &[NodeInfo]) -> AppResult<Vec<DeviceEntry>> {
    let devices = host
        .devices()
        .map_err(|error| AppError::new(format!("cpal devices() failed: {error}")))?;
    let mut entries = Vec::new();
    for device in devices {
        let id = device
            .id()
            .map(|id| id.id().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string());
        let description = device
            .description()
            .map(|description| description.name().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string());
        let node = registry_nodes.iter().find(|node| node.name == id).cloned();
        let supports_input = device.supports_input();
        let supports_output = device.supports_output();
        let default_input = device.default_input_config().ok();
        let default_output = device.default_output_config().ok();
        entries.push(DeviceEntry {
            device,
            id,
            description,
            supports_input,
            supports_output,
            default_input,
            default_output,
            node,
        });
    }
    Ok(entries)
}

/// Returns true for a physical output sink that may be selected by the user.
///
/// Own virtual nodes, cpal's synthetic default devices, virtual nodes without
/// `device.id`, and non-sink nodes are excluded.
pub fn is_physical_output(entry: &DeviceEntry) -> bool {
    is_physical_output_parts(&entry.id, entry.supports_output, entry.node.as_ref())
}

fn is_physical_output_parts(id: &str, supports_output: bool, node: Option<&NodeInfo>) -> bool {
    if !supports_output {
        return false;
    }
    if id == SINK_NAME || id == SOURCE_NAME {
        return false;
    }
    if matches!(id, "sink_default" | "input_default" | "output_default") {
        return false;
    }
    match node {
        Some(node) => node.media_class == "Audio/Sink" && node.has_device_id,
        // Windows/macOS have no PipeWire registry metadata; every non-virtual
        // cpal output device is selectable there.
        None => cfg!(not(target_os = "linux")),
    }
}

/// All selectable physical outputs.
pub fn physical_outputs(entries: &[DeviceEntry]) -> Vec<&DeviceEntry> {
    entries
        .iter()
        .filter(|entry| is_physical_output(entry))
        .collect()
}

/// Formats candidate outputs for error messages and listings.
pub fn format_candidates(entries: &[&DeviceEntry]) -> String {
    if entries.is_empty() {
        return "(none)".to_string();
    }
    entries
        .iter()
        .map(|entry| format!("{} ({})", entry.description, entry.id))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Resolves a unique physical output by a case-insensitive id/description substring.
pub fn resolve_physical_output<'a>(
    entries: &'a [DeviceEntry],
    query: &str,
) -> AppResult<&'a DeviceEntry> {
    let needle = query.to_lowercase();
    let candidates: Vec<&DeviceEntry> = entries
        .iter()
        .filter(|entry| is_physical_output(entry))
        .collect();
    let matched: Vec<&DeviceEntry> = candidates
        .iter()
        .copied()
        .filter(|entry| {
            entry.id.to_lowercase().contains(&needle)
                || entry.description.to_lowercase().contains(&needle)
        })
        .collect();
    match matched.as_slice() {
        [entry] => Ok(*entry),
        [] => Err(AppError::new(format!(
            "no physical output matches '{query}'; candidates: {}",
            format_candidates(&candidates)
        ))),
        _ => Err(AppError::new(format!(
            "output '{query}' is ambiguous: {}",
            format_candidates(&matched)
        ))),
    }
}

/// Finds a selectable physical output by its exact cpal device id.
pub fn find_physical_output_by_id<'a>(
    entries: &'a [DeviceEntry],
    id: &str,
) -> Option<&'a DeviceEntry> {
    entries
        .iter()
        .find(|entry| entry.id == id && is_physical_output(entry))
}

/// Selects a 48 kHz stereo F32 stream configuration on `device`.
pub fn select_config(device: &Device, input: bool, rate: u32) -> AppResult<StreamConfig> {
    let ranges: Vec<_> = if input {
        device
            .supported_input_configs()
            .map_err(|error| AppError::new(format!("supported_input_configs failed: {error}")))?
            .collect()
    } else {
        device
            .supported_output_configs()
            .map_err(|error| AppError::new(format!("supported_output_configs failed: {error}")))?
            .collect()
    };
    let mut description = String::new();
    for range in &ranges {
        description.push_str(&format!(
            " [{} ch {:?} {}-{} Hz]",
            range.channels(),
            range.sample_format(),
            range.min_sample_rate(),
            range.max_sample_rate()
        ));
        if range.channels() == CHANNELS
            && range.sample_format() == SampleFormat::F32
            && range.min_sample_rate() <= rate
            && rate <= range.max_sample_rate()
        {
            return Ok(StreamConfig {
                channels: CHANNELS,
                sample_rate: rate,
                buffer_size: BufferSize::Default,
            });
        }
    }
    Err(AppError::new(format!(
        "device does not support {CHANNELS} ch F32 at {rate} Hz; supported:{description}"
    )))
}

/// Formats a supported stream configuration for display.
pub fn format_stream_config(config: Option<&SupportedStreamConfig>) -> String {
    match config {
        Some(config) => format!(
            "{} Hz, {} ch, {:?}",
            config.sample_rate(),
            config.channels(),
            config.sample_format()
        ),
        None => "none".to_string(),
    }
}

/// Validates that a device entry is the application's virtual source or sink.
pub fn is_own_virtual_node(entry: &DeviceEntry, expected_name: &str, expected_class: &str) -> bool {
    is_own_virtual_parts(
        &entry.id,
        entry.node.as_ref(),
        expected_name,
        expected_class,
    )
}

fn is_own_virtual_parts(
    id: &str,
    node: Option<&NodeInfo>,
    expected_name: &str,
    expected_class: &str,
) -> bool {
    id == expected_name
        && node.is_some_and(|node| node.media_class == expected_class && !node.has_device_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, media_class: &str, has_device_id: bool) -> NodeInfo {
        NodeInfo {
            id: 1,
            name: name.to_string(),
            description: name.to_string(),
            media_class: media_class.to_string(),
            has_device_id,
        }
    }

    #[test]
    fn physical_output_filter_excludes_own_synthetic_and_virtual_nodes() {
        let physical = node("alsa_output.usb-test", "Audio/Sink", true);
        assert!(is_physical_output_parts(
            "alsa_output.usb-test",
            true,
            Some(&physical)
        ));

        let own_sink = node(SINK_NAME, "Audio/Sink", false);
        assert!(!is_physical_output_parts(SINK_NAME, true, Some(&own_sink)));

        let other_virtual = node("some-virtual-sink", "Audio/Sink", false);
        assert!(!is_physical_output_parts(
            "some-virtual-sink",
            true,
            Some(&other_virtual)
        ));

        assert!(!is_physical_output_parts("output_default", true, None));
        assert!(!is_physical_output_parts("sink_default", true, None));

        let source = node("alsa_input.usb-test", "Audio/Source", true);
        assert!(!is_physical_output_parts(
            "alsa_input.usb-test",
            false,
            Some(&source)
        ));

        let weird = node("weird", "Audio/Source", true);
        assert!(!is_physical_output_parts("weird", true, Some(&weird)));
    }

    #[test]
    fn own_virtual_node_check_requires_matching_class_and_no_device_id() {
        let source = node(SOURCE_NAME, "Audio/Source", false);
        assert!(is_own_virtual_parts(
            SOURCE_NAME,
            Some(&source),
            SOURCE_NAME,
            "Audio/Source"
        ));
        assert!(!is_own_virtual_parts(
            SOURCE_NAME,
            Some(&source),
            SINK_NAME,
            "Audio/Sink"
        ));
        let with_device_id = node(SOURCE_NAME, "Audio/Source", true);
        assert!(!is_own_virtual_parts(
            SOURCE_NAME,
            Some(&with_device_id),
            SOURCE_NAME,
            "Audio/Source"
        ));
    }
}

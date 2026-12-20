#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("pw_spike requires Linux and PipeWire");
    std::process::exit(1);
}

#[cfg(target_os = "linux")]
mod linux {
    //! Stage 3 PipeWire spike.
    //!
    //! Creates the HeadMorph virtual loopback pair in the process's own PipeWire
    //! context, lists the devices exposed through the cpal PipeWire host, and can
    //! run a self-test (cpal output into the virtual sink -> cpal capture from the
    //! paired source) or play a tone to an explicitly selected physical output.

    use std::cell::RefCell;
    use std::error::Error;
    use std::ffi::CString;
    use std::fmt;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{
        BufferSize, Device, Host, HostId, SampleFormat, StreamConfig, SupportedStreamConfig,
    };
    use pipewire::context::ContextRc;
    use pipewire::core::CoreRc;
    use pipewire::loop_::Timeout;
    use pipewire::main_loop::MainLoopRc;
    use pipewire::registry::GlobalObject;
    use pipewire::spa::utils::dict::DictRef;
    use pipewire::types::ObjectType;

    const SINK_NAME: &str = "headmorph-spike-sink";
    const SOURCE_NAME: &str = "headmorph-spike-source";
    const SINK_DESCRIPTION: &str = "HeadMorph Spike Sink";
    const SOURCE_DESCRIPTION: &str = "HeadMorph Spike Source";
    const SAMPLE_RATE: u32 = 48_000;
    const CHANNELS: u16 = 2;

    #[derive(Debug)]
    struct SpikeError(String);

    impl SpikeError {
        fn new(message: impl Into<String>) -> Self {
            Self(message.into())
        }
    }

    impl fmt::Display for SpikeError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str(&self.0)
        }
    }

    impl Error for SpikeError {}

    #[derive(Debug, Clone)]
    struct Options {
        seconds: f64,
        list: bool,
        self_test: bool,
        output: Option<String>,
        fallback_native: bool,
        tone_hz: f64,
    }

    impl Default for Options {
        fn default() -> Self {
            Self {
                seconds: 3.0,
                list: false,
                self_test: false,
                output: None,
                fallback_native: false,
                tone_hz: 440.0,
            }
        }
    }

    fn parse_options(args: &[String]) -> Result<Options, SpikeError> {
        let mut options = Options::default();
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--seconds" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| SpikeError::new("--seconds needs a value"))?;
                    options.seconds = value.parse::<f64>().map_err(|error| {
                        SpikeError::new(format!("invalid --seconds value: {error}"))
                    })?;
                    if !options.seconds.is_finite() || options.seconds <= 0.0 {
                        return Err(SpikeError::new("--seconds must be a positive number"));
                    }
                    index += 2;
                }
                "--list" => {
                    options.list = true;
                    index += 1;
                }
                "--self-test" => {
                    options.self_test = true;
                    index += 1;
                }
                "--fallback-native" => {
                    options.fallback_native = true;
                    index += 1;
                }
                "--output" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| SpikeError::new("--output needs a device name substring"))?;
                    options.output = Some(value.clone());
                    index += 2;
                }
                "--tone" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| SpikeError::new("--tone needs a frequency in Hz"))?;
                    options.tone_hz = value.parse::<f64>().map_err(|error| {
                        SpikeError::new(format!("invalid --tone value: {error}"))
                    })?;
                    if !options.tone_hz.is_finite() || options.tone_hz <= 0.0 {
                        return Err(SpikeError::new("--tone must be a positive frequency"));
                    }
                    index += 2;
                }
                other => {
                    return Err(SpikeError::new(format!(
                        "unknown option '{other}' (try --help)"
                    )));
                }
            }
        }
        Ok(options)
    }

    fn print_help() {
        println!(
            "pw_spike {}\n\nUsage:\n  pw_spike [--list] [--self-test] [--output <SUBSTR>] [--fallback-native]\n           [--seconds <SECONDS>] [--tone <HZ>]\n\nCreates the HeadMorph virtual loopback pair (Audio/Sink + Audio/Source, F32 48 kHz stereo),\nlists cpal PipeWire devices, and optionally runs:\n  --self-test        play a tone into the virtual sink and capture it from the paired source\n  --output <SUBSTR>  play a tone to the matching physical output device\n  --list             only list the devices, then exit\n  --fallback-native  if 48 kHz output fails, retry at the device default rate\n  --seconds <N>      how long to run the streams (default 3)\n  --tone <HZ>        tone frequency (default 440)",
            env!("CARGO_PKG_VERSION")
        );
    }

    #[derive(Debug, Clone)]
    struct NodeInfo {
        id: u32,
        name: String,
        description: String,
        media_class: String,
        has_device_id: bool,
    }

    fn collect_nodes(core: &CoreRc, main_loop: &MainLoopRc) -> Result<Vec<NodeInfo>, SpikeError> {
        let registry = core.get_registry_rc().map_err(|error| {
            SpikeError::new(format!("failed to get PipeWire registry: {error}"))
        })?;
        let nodes = Rc::new(RefCell::new(Vec::<NodeInfo>::new()));
        let nodes_ref = nodes.clone();
        let _listener = registry
            .add_listener_local()
            .global(move |object: &GlobalObject<&DictRef>| {
                if object.type_ != ObjectType::Node {
                    return;
                }
                let Some(properties) = object.props else {
                    return;
                };
                let get = |key: &str| properties.get(key).unwrap_or("").to_string();
                nodes_ref.borrow_mut().push(NodeInfo {
                    id: object.id,
                    name: get("node.name"),
                    description: get("node.description"),
                    media_class: get("media.class"),
                    has_device_id: properties.get("device.id").is_some(),
                });
            })
            .register();
        core.sync(0)
            .map_err(|error| SpikeError::new(format!("PipeWire sync failed: {error}")))?;
        for _ in 0..5 {
            main_loop
                .loop_()
                .iterate(Timeout::Finite(Duration::from_millis(20)));
        }
        let collected = nodes.borrow().clone();
        Ok(collected)
    }

    fn load_loopback_module(context: &ContextRc) -> Result<(), SpikeError> {
        let arguments = format!(
            "\
         capture.props = {{ \
           node.name = \"{SINK_NAME}\" \
           node.description = \"{SINK_DESCRIPTION}\" \
           media.class = \"Audio/Sink\" \
           node.virtual = true \
           node.passive = true \
           node.always-process = true \
           node.autoconnect = false \
           node.dont-reconnect = true \
           target.delay-connect = true \
           audio.format = \"F32\" \
           audio.rate = {SAMPLE_RATE} \
           audio.position = \"FL,FR\" \
         }} \
         playback.props = {{ \
           node.name = \"{SOURCE_NAME}\" \
           node.description = \"{SOURCE_DESCRIPTION}\" \
           media.class = \"Audio/Source\" \
           node.virtual = true \
           node.autoconnect = false \
           audio.format = \"F32\" \
           audio.rate = {SAMPLE_RATE} \
           audio.position = \"FL,FR\" \
         }}"
        );
        let module_name = CString::new("libpipewire-module-loopback")
            .map_err(|error| SpikeError::new(format!("module name is invalid: {error}")))?;
        let module_arguments = CString::new(arguments)
            .map_err(|error| SpikeError::new(format!("loopback arguments are invalid: {error}")))?;
        // SAFETY: both C strings are valid and NUL-terminated and outlive the call;
        // `context` is a live PipeWire context owned by the caller. The loaded module
        // stays alive as long as the context and is released when the context drops.
        let module = unsafe {
            pipewire::sys::pw_context_load_module(
                context.as_raw_ptr(),
                module_name.as_ptr(),
                module_arguments.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        if module.is_null() {
            return Err(SpikeError::new(
                "pw_context_load_module(libpipewire-module-loopback) returned null",
            ));
        }
        Ok(())
    }

    #[derive(Clone)]
    struct DeviceEntry {
        device: Device,
        id: String,
        description: String,
        supports_input: bool,
        supports_output: bool,
        default_input: Option<SupportedStreamConfig>,
        default_output: Option<SupportedStreamConfig>,
        node: Option<NodeInfo>,
    }

    impl DeviceEntry {
        fn is_virtual(&self) -> Option<bool> {
            self.node.as_ref().map(|node| !node.has_device_id)
        }

        fn format_supported(config: &Option<SupportedStreamConfig>) -> String {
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
    }

    fn enumerate_devices(
        host: &Host,
        registry_nodes: &[NodeInfo],
    ) -> Result<Vec<DeviceEntry>, SpikeError> {
        let devices = host
            .devices()
            .map_err(|error| SpikeError::new(format!("cpal devices() failed: {error}")))?;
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

    fn print_devices(entries: &[DeviceEntry]) {
        println!("\ncpal PipeWire devices ({}):", entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let node = match &entry.node {
                Some(node) => format!("class={} virtual={}", node.media_class, !node.has_device_id),
                None => "not in registry".to_string(),
            };
            println!(
                "  [{index}] id=\"{}\" description=\"{}\" input={} output={} default_in=({}) default_out=({}) {node}",
                entry.id,
                entry.description,
                entry.supports_input,
                entry.supports_output,
                DeviceEntry::format_supported(&entry.default_input),
                DeviceEntry::format_supported(&entry.default_output),
            );
        }
    }

    fn select_config(device: &Device, input: bool, rate: u32) -> Result<StreamConfig, SpikeError> {
        let ranges: Vec<_> = if input {
            device
                .supported_input_configs()
                .map_err(|error| {
                    SpikeError::new(format!("supported_input_configs failed: {error}"))
                })?
                .collect()
        } else {
            device
                .supported_output_configs()
                .map_err(|error| {
                    SpikeError::new(format!("supported_output_configs failed: {error}"))
                })?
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
        Err(SpikeError::new(format!(
            "device does not support {CHANNELS} ch F32 at {rate} Hz; supported:{description}"
        )))
    }

    #[derive(Debug, Default)]
    struct InputStats {
        callbacks: u64,
        frames: u64,
        samples: u64,
        peak: f32,
        energy: f64,
    }

    #[derive(Debug, Default)]
    struct OutputStats {
        callbacks: u64,
        frames: u64,
    }

    fn build_input_stream(
        device: &Device,
        config: StreamConfig,
        shutting_down: Arc<AtomicBool>,
    ) -> Result<(cpal::Stream, Arc<Mutex<InputStats>>), SpikeError> {
        let channels = usize::from(config.channels);
        let stats = Arc::new(Mutex::new(InputStats::default()));
        let callback_stats = stats.clone();
        let stream = device
            .build_input_stream::<f32, _, _>(
                config,
                move |data: &[f32], _info| {
                    let mut stats = callback_stats
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    stats.callbacks += 1;
                    stats.frames += (data.len() / channels) as u64;
                    stats.samples += data.len() as u64;
                    for &sample in data {
                        stats.peak = stats.peak.max(sample.abs());
                        stats.energy += f64::from(sample) * f64::from(sample);
                    }
                },
                move |error| {
                    if !shutting_down.load(Ordering::Relaxed) {
                        eprintln!("input stream error: {error}");
                    }
                },
                Some(Duration::from_secs(2)),
            )
            .map_err(|error| SpikeError::new(format!("failed to build input stream: {error}")))?;
        Ok((stream, stats))
    }

    fn build_tone_stream(
        device: &Device,
        config: StreamConfig,
        tone_hz: f64,
        shutting_down: Arc<AtomicBool>,
    ) -> Result<(cpal::Stream, Arc<Mutex<OutputStats>>), SpikeError> {
        let channels = usize::from(config.channels);
        let rate = f64::from(config.sample_rate);
        let step = tone_hz / rate;
        let stats = Arc::new(Mutex::new(OutputStats::default()));
        let callback_stats = stats.clone();
        let mut phase = 0.0_f64;
        let stream = device
            .build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _info| {
                    let mut stats = callback_stats
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    for frame in data.chunks_mut(channels) {
                        let value = (phase * std::f64::consts::TAU).sin() as f32 * 0.25;
                        for slot in frame {
                            *slot = value;
                        }
                        phase += step;
                        if phase >= 1.0 {
                            phase -= 1.0;
                        }
                        stats.frames += 1;
                    }
                    stats.callbacks += 1;
                },
                move |error| {
                    if !shutting_down.load(Ordering::Relaxed) {
                        eprintln!("output stream error: {error}");
                    }
                },
                Some(Duration::from_secs(2)),
            )
            .map_err(|error| SpikeError::new(format!("failed to build output stream: {error}")))?;
        Ok((stream, stats))
    }

    fn find_entry<'a>(entries: &'a [DeviceEntry], id: &str) -> Result<&'a DeviceEntry, SpikeError> {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| SpikeError::new(format!("cpal device '{id}' not found")))
    }

    fn format_candidates(entries: &[&DeviceEntry]) -> String {
        if entries.is_empty() {
            return "(none)".to_string();
        }
        entries
            .iter()
            .map(|entry| format!("{} ({})", entry.description, entry.id))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn select_physical_output<'a>(
        entries: &'a [DeviceEntry],
        filter: &str,
    ) -> Result<&'a DeviceEntry, SpikeError> {
        let needle = filter.to_lowercase();
        let candidates: Vec<&DeviceEntry> = entries
            .iter()
            .filter(|entry| entry.supports_output)
            .filter(|entry| entry.id != SINK_NAME && entry.id != SOURCE_NAME)
            .filter(|entry| !matches!(entry.id.as_str(), "sink_default" | "output_default"))
            .collect();
        let matched: Vec<&DeviceEntry> = candidates
            .iter()
            .copied()
            .filter(|entry| {
                entry.description.to_lowercase().contains(&needle)
                    || entry.id.to_lowercase().contains(&needle)
            })
            .collect();
        let chosen = match matched.as_slice() {
            [entry] => *entry,
            [] => {
                let available = format_candidates(&candidates);
                return Err(SpikeError::new(format!(
                    "no physical output matches '{filter}'; candidates: {available}"
                )));
            }
            _ => {
                let available = format_candidates(&matched);
                return Err(SpikeError::new(format!(
                    "output '{filter}' is ambiguous: {available}"
                )));
            }
        };
        if chosen.is_virtual() == Some(true) {
            return Err(SpikeError::new(format!(
                "device '{}' ({}) has no device.id and is treated as virtual",
                chosen.description, chosen.id
            )));
        }
        Ok(chosen)
    }

    fn run(options: &Options) -> Result<(), SpikeError> {
        pipewire::init();
        let main_loop = MainLoopRc::new(None)
            .map_err(|error| SpikeError::new(format!("MainLoopRc::new failed: {error}")))?;
        let context = ContextRc::new(&main_loop, None)
            .map_err(|error| SpikeError::new(format!("ContextRc::new failed: {error}")))?;
        let core = context
            .connect_rc(None)
            .map_err(|error| SpikeError::new(format!("connect_rc failed: {error}")))?;

        load_loopback_module(&context)?;

        let deadline = Instant::now() + Duration::from_secs(3);
        let nodes = loop {
            let nodes = collect_nodes(&core, &main_loop)?;
            let has_sink = nodes.iter().any(|node| node.name == SINK_NAME);
            let has_source = nodes.iter().any(|node| node.name == SOURCE_NAME);
            if has_sink && has_source {
                break nodes;
            }
            if Instant::now() >= deadline {
                return Err(SpikeError::new(format!(
                    "virtual nodes did not appear; registry nodes: {nodes:?}"
                )));
            }
        };

        let sink_node = nodes
            .iter()
            .find(|node| node.name == SINK_NAME)
            .ok_or_else(|| SpikeError::new("sink node missing from registry"))?;
        let source_node = nodes
            .iter()
            .find(|node| node.name == SOURCE_NAME)
            .ok_or_else(|| SpikeError::new("source node missing from registry"))?;
        println!(
            "registry: sink id={} name={} description=\"{}\" class={} virtual={}",
            sink_node.id,
            sink_node.name,
            sink_node.description,
            sink_node.media_class,
            !sink_node.has_device_id
        );
        println!(
            "registry: source id={} name={} description=\"{}\" class={} virtual={}",
            source_node.id,
            source_node.name,
            source_node.description,
            source_node.media_class,
            !source_node.has_device_id
        );
        if sink_node.media_class != "Audio/Sink" || source_node.media_class != "Audio/Source" {
            return Err(SpikeError::new("virtual node media.class is unexpected"));
        }
        if sink_node.has_device_id || source_node.has_device_id {
            return Err(SpikeError::new(
                "virtual nodes unexpectedly carry device.id",
            ));
        }

        let host = cpal::host_from_id(HostId::PipeWire)
            .map_err(|error| SpikeError::new(format!("cpal PipeWire host unavailable: {error}")))?;
        let entries = enumerate_devices(&host, &nodes)?;
        print_devices(&entries);

        let sink_entry = find_entry(&entries, SINK_NAME)?;
        let source_entry = find_entry(&entries, SOURCE_NAME)?;
        if !sink_entry.supports_output || !source_entry.supports_input {
            return Err(SpikeError::new(
                "own sink is not an output or own source is not an input in cpal",
            ));
        }
        if sink_entry.is_virtual() != Some(true) || source_entry.is_virtual() != Some(true) {
            return Err(SpikeError::new(
                "virtual detection via missing device.id failed for own nodes",
            ));
        }
        println!(
            "PASS: own sink visible as output, own source visible as input, both virtual (no device.id)"
        );

        if options.list {
            println!("list mode: exiting, virtual nodes will be released");
            return Ok(());
        }

        let shutting_down = Arc::new(AtomicBool::new(false));
        let input_config = select_config(&source_entry.device, true, SAMPLE_RATE)?;
        let (input_stream, input_stats) =
            build_input_stream(&source_entry.device, input_config, shutting_down.clone())?;
        input_stream
            .play()
            .map_err(|error| SpikeError::new(format!("input play failed: {error}")))?;
        println!(
            "capture stream started on \"{}\" ({} Hz, {} ch, F32)",
            source_entry.description, SAMPLE_RATE, CHANNELS
        );

        let mut output_streams: Vec<(cpal::Stream, Arc<Mutex<OutputStats>>, String)> = Vec::new();

        if options.self_test {
            let config = select_config(&sink_entry.device, false, SAMPLE_RATE)?;
            let (stream, stats) = build_tone_stream(
                &sink_entry.device,
                config,
                options.tone_hz,
                shutting_down.clone(),
            )?;
            stream.play().map_err(|error| {
                SpikeError::new(format!("self-test output play failed: {error}"))
            })?;
            println!(
                "self-test: playing {:.1} Hz into \"{}\"",
                options.tone_hz, sink_entry.description
            );
            output_streams.push((stream, stats, "self-test".to_string()));
        }

        if let Some(filter) = &options.output {
            let entry = select_physical_output(&entries, filter)?;
            let config = match select_config(&entry.device, false, SAMPLE_RATE) {
                Ok(config) => {
                    println!(
                        "physical output \"{}\" ({}) accepts 48 kHz stereo F32",
                        entry.description, entry.id
                    );
                    config
                }
                Err(error) if options.fallback_native => {
                    println!(
                        "48 kHz config failed for \"{}\": {error}",
                        entry.description
                    );
                    let default = entry.default_output.as_ref().ok_or_else(|| {
                        SpikeError::new(format!(
                            "no default output config for \"{}\"",
                            entry.description
                        ))
                    })?;
                    if default.sample_format() != SampleFormat::F32 {
                        return Err(SpikeError::new(format!(
                            "native fallback is not F32: {:?}",
                            default.sample_format()
                        )));
                    }
                    println!(
                        "falling back to native config: {} Hz, {} ch, {:?}",
                        default.sample_rate(),
                        default.channels(),
                        default.sample_format()
                    );
                    default.config()
                }
                Err(error) => return Err(error),
            };
            let (stream, stats) = build_tone_stream(
                &entry.device,
                config,
                options.tone_hz,
                shutting_down.clone(),
            )?;
            stream
                .play()
                .map_err(|error| SpikeError::new(format!("output play failed: {error}")))?;
            println!(
                "physical output: playing {:.1} Hz to \"{}\" ({})",
                options.tone_hz, entry.description, entry.id
            );
            output_streams.push((stream, stats, "physical".to_string()));
        }

        let deadline = Instant::now() + Duration::from_secs_f64(options.seconds);
        while Instant::now() < deadline {
            main_loop
                .loop_()
                .iterate(Timeout::Finite(Duration::from_millis(50)));
        }

        let (callbacks, frames, samples, peak, energy) = {
            let stats = input_stats
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                stats.callbacks,
                stats.frames,
                stats.samples,
                stats.peak,
                stats.energy,
            )
        };
        let rms = if samples > 0 {
            (energy / samples as f64).sqrt()
        } else {
            0.0
        };
        println!("capture: {callbacks} callbacks, {frames} frames, peak={peak:.4}, rms={rms:.4}");
        for (_, stats, label) in &output_streams {
            let stats = stats
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            println!(
                "output ({label}): {} callbacks, {} frames",
                stats.callbacks, stats.frames
            );
        }

        if options.self_test {
            if callbacks == 0 || peak < 0.01 {
                return Err(SpikeError::new(format!(
                    "self-test failed: captured peak {peak} (expected the loopback tone)"
                )));
            }
            println!("PASS: self-test captured the tone from the virtual loopback source");
        }
        shutting_down.store(true, Ordering::Relaxed);
        drop(input_stream);
        drop(output_streams);
        println!("releasing virtual nodes");
        Ok(())
    }

    pub(crate) fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.iter().any(|arg| arg == "--help" || arg == "-h") {
            print_help();
            return;
        }
        let result = parse_options(&args).and_then(|options| run(&options));
        if let Err(error) = result {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
use std::cell::RefCell;
#[cfg(target_os = "linux")]
use std::ffi::CString;
#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(target_os = "linux")]
use pipewire::context::ContextRc;
#[cfg(target_os = "linux")]
use pipewire::core::CoreRc;
#[cfg(target_os = "linux")]
use pipewire::loop_::Timeout;
#[cfg(target_os = "linux")]
use pipewire::main_loop::MainLoopRc;
#[cfg(target_os = "linux")]
use pipewire::registry::GlobalObject;
#[cfg(target_os = "linux")]
use pipewire::spa::utils::dict::DictRef;
#[cfg(target_os = "linux")]
use pipewire::types::ObjectType;

#[cfg(any(target_os = "linux", test))]
use crate::SAMPLE_RATE_HZ;
#[cfg(target_os = "linux")]
use crate::error::AppError;
use crate::error::AppResult;

/// Node name of the HeadMorph virtual sink (system audio plays into it).
pub const SINK_NAME: &str = "headmorph-sink";
/// Node name of the paired virtual source (the application captures from it).
pub const SOURCE_NAME: &str = "headmorph-source";
/// Human-readable description of the virtual sink.
pub const SINK_DESCRIPTION: &str = "HeadMorph Virtual Sink";
/// Human-readable description of the virtual source.
pub const SOURCE_DESCRIPTION: &str = "HeadMorph Virtual Source";

/// A node discovered in the PipeWire registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    /// Registry object id.
    pub id: u32,
    /// `node.name` property.
    pub name: String,
    /// `node.description` property.
    pub description: String,
    /// `media.class` property.
    pub media_class: String,
    /// True when the node has a `device.id` property (i.e. is not virtual).
    pub has_device_id: bool,
}

/// Connection to PipeWire in the process's own main loop and context.
#[cfg(target_os = "linux")]
pub struct PipeWireSession {
    main_loop: MainLoopRc,
    _context: ContextRc,
    core: CoreRc,
}

#[cfg(target_os = "linux")]
impl PipeWireSession {
    /// Connects to the running PipeWire daemon.
    pub fn connect() -> AppResult<Self> {
        pipewire::init();
        let main_loop = MainLoopRc::new(None).map_err(|error| {
            AppError::new(format!("failed to create PipeWire main loop: {error}"))
        })?;
        let context = ContextRc::new(&main_loop, None).map_err(|error| {
            AppError::new(format!("failed to create PipeWire context: {error}"))
        })?;
        let core = context
            .connect_rc(None)
            .map_err(|error| AppError::new(format!("failed to connect to PipeWire: {error}")))?;
        Ok(Self {
            main_loop,
            _context: context,
            core,
        })
    }

    /// Processes PipeWire events for at most `timeout`.
    pub fn pump(&self, timeout: Duration) {
        self.main_loop.loop_().iterate(Timeout::Finite(timeout));
    }

    /// Collects node information from the PipeWire registry.
    pub fn collect_nodes(&self) -> AppResult<Vec<NodeInfo>> {
        let registry = self
            .core
            .get_registry_rc()
            .map_err(|error| AppError::new(format!("failed to get PipeWire registry: {error}")))?;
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
        self.core
            .sync(0)
            .map_err(|error| AppError::new(format!("PipeWire sync failed: {error}")))?;
        for _ in 0..4 {
            self.pump(Duration::from_millis(10));
        }
        let collected = nodes.borrow().clone();
        Ok(collected)
    }

    fn load_loopback_module(&self, arguments: &str) -> AppResult<()> {
        let module_name = CString::new("libpipewire-module-loopback")
            .map_err(|error| AppError::new(format!("module name is invalid: {error}")))?;
        let module_arguments = CString::new(arguments)
            .map_err(|error| AppError::new(format!("loopback arguments are invalid: {error}")))?;
        // SAFETY: both C strings are valid and NUL-terminated and outlive the call;
        // `self._context` is a live PipeWire context owned by the caller. The loaded
        // module stays alive as long as the context and is released when it drops.
        let module = unsafe {
            pipewire::sys::pw_context_load_module(
                self._context.as_raw_ptr(),
                module_name.as_ptr(),
                module_arguments.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        if module.is_null() {
            return Err(AppError::new(
                "pw_context_load_module(libpipewire-module-loopback) returned null",
            ));
        }
        Ok(())
    }
}

/// The application's virtual loopback pair: an `Audio/Sink` for system audio
/// and a paired `Audio/Source` that the application captures from.
///
/// On Windows/macOS no in-process virtual nodes exist: the struct is a no-op
/// and the engine captures from the system default input, so an external
/// virtual audio cable can be used instead of PipeWire loopback.
pub struct VirtualNodes {
    #[cfg(target_os = "linux")]
    session: PipeWireSession,
}

#[cfg(target_os = "linux")]
impl VirtualNodes {
    /// Creates the loopback module and waits until both virtual nodes appear.
    pub fn create() -> AppResult<Self> {
        let session = PipeWireSession::connect()?;
        session.load_loopback_module(&loopback_arguments())?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let nodes = session.collect_nodes()?;
            let has_sink = nodes.iter().any(|node| {
                node.name == SINK_NAME && node.media_class == "Audio/Sink" && !node.has_device_id
            });
            let has_source = nodes.iter().any(|node| {
                node.name == SOURCE_NAME
                    && node.media_class == "Audio/Source"
                    && !node.has_device_id
            });
            if has_sink && has_source {
                return Ok(Self { session });
            }
            if Instant::now() >= deadline {
                return Err(AppError::new(
                    "virtual PipeWire nodes did not appear within 3 seconds",
                ));
            }
            session.pump(Duration::from_millis(20));
        }
    }

    /// Processes PipeWire events for at most `timeout`.
    pub fn pump(&self, timeout: Duration) {
        self.session.pump(timeout);
    }

    /// Collects current registry nodes.
    pub fn collect_nodes(&self) -> AppResult<Vec<NodeInfo>> {
        self.session.collect_nodes()
    }
}

#[cfg(not(target_os = "linux"))]
impl VirtualNodes {
    /// No-op on platforms without PipeWire; external virtual audio cables are used.
    pub fn create() -> AppResult<Self> {
        Ok(Self {})
    }

    /// Processes platform audio events for at most `timeout` (no-op here).
    pub fn pump(&self, _timeout: Duration) {}

    /// No PipeWire registry exists on this platform.
    pub fn collect_nodes(&self) -> AppResult<Vec<NodeInfo>> {
        Ok(Vec::new())
    }
}

#[cfg(any(target_os = "linux", test))]
fn loopback_arguments() -> String {
    format!(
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
           audio.rate = {SAMPLE_RATE_HZ} \
           audio.position = \"FL,FR\" \
         }} \
         playback.props = {{ \
           node.name = \"{SOURCE_NAME}\" \
           node.description = \"{SOURCE_DESCRIPTION}\" \
           media.class = \"Audio/Source\" \
           node.virtual = true \
           node.autoconnect = false \
           audio.format = \"F32\" \
           audio.rate = {SAMPLE_RATE_HZ} \
           audio.position = \"FL,FR\" \
         }}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_arguments_carry_required_properties() {
        let arguments = loopback_arguments();
        for needle in [
            SINK_NAME,
            SOURCE_NAME,
            SINK_DESCRIPTION,
            SOURCE_DESCRIPTION,
            "media.class = \"Audio/Sink\"",
            "media.class = \"Audio/Source\"",
            "node.autoconnect = false",
            "node.dont-reconnect = true",
            "target.delay-connect = true",
            "node.virtual = true",
            "audio.format = \"F32\"",
            "audio.rate = 48000",
            "audio.position = \"FL,FR\"",
        ] {
            assert!(arguments.contains(needle), "missing property: {needle}");
        }
        assert_eq!(crate::CHANNELS, 2);
    }
}

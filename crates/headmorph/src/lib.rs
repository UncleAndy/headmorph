//! HeadMorph application library.
//!
//! Configuration, PipeWire virtual nodes, cpal device discovery, the audio
//! pipeline and the application state machine.

pub mod catalog;
pub mod config;
pub mod devices;
pub mod engine;
pub mod error;
pub mod i18n;
pub mod models;
pub mod processor;
pub mod ring;
pub mod settings_window;
pub mod state;
pub mod tray;
pub mod virtual_nodes;
pub mod volume;

/// Sample rate fixed for the MVP (virtual sink and FIR run at 48 kHz).
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Channel count of the stereo pipeline.
pub const CHANNELS: u16 = 2;

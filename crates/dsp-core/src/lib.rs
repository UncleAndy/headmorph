//! DSP primitives for TruePhone.
//!
//! The crate is independent of PipeWire and the UI: it designs the minimum-phase
//! correction filter, evaluates its magnitude response and applies it offline.

pub mod convolution;
pub mod fir;
pub mod streaming;

pub use convolution::convolve;
pub use fir::{FirError, design_minimum_phase_fir, magnitude_response_db};
pub use streaming::{DEFAULT_BLOCK_LEN, StreamingConvolver, StreamingError};

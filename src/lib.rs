//! Track Record Sensor Library
//!
//! High-frequency inertial sensor capture for mobile devices.
//! Designed for roller coaster force logging where the device is
//! inaccessible during capture.

pub mod codec;
pub mod core;
pub mod dejitter;
pub mod detector;
pub mod export;
pub mod ingest;
pub mod live;
pub mod platform;
pub mod processing;
pub mod storage;
pub mod types;

mod errmsg;

pub use core::TrackRecordCore;
pub use live::LiveDataCallback;
pub use types::*;

uniffi::setup_scaffolding!();

//! Android sensor backend using NDK.

mod sensor;
mod direct;
mod jni;

pub use sensor::AndroidSensorBackend;

use crossbeam_channel::Sender;
use crate::types::{RawSample, SensorError};
use crate::platform::SensorBackend;

/// Create Android sensor backend
pub fn create_backend(tx: Sender<RawSample>) -> Result<Box<dyn SensorBackend>, SensorError> {
    Ok(Box::new(AndroidSensorBackend::new(tx)?))
}

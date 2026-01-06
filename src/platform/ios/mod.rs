//! iOS sensor backend using CoreMotion.

mod coremotion;
mod version;

pub use coremotion::IosSensorBackend;

use crossbeam_channel::Sender;
use crate::types::{RawSample, SensorError};
use crate::platform::SensorBackend;

/// Create iOS sensor backend
pub fn create_backend(tx: Sender<RawSample>) -> Result<Box<dyn SensorBackend>, SensorError> {
    Ok(Box::new(IosSensorBackend::new(tx)?))
}

//! Platform sensor abstraction layer.
//!
//! Defines traits for sensor backends and factories, enabling
//! dependency injection for testing.

#[cfg(target_os = "android")]
pub mod android;

#[cfg(target_os = "ios")]
pub mod ios;

pub mod mock;

use crossbeam_channel::Sender;

use crate::types::{CaptureRate, RawSample, SensorCapabilities, SensorError};

/// Platform sensor backend trait
///
/// Implementations must be Send + Sync for cross-thread usage.
/// The backend owns sensor resources and pushes samples through the channel.
pub trait SensorBackend: Send {
    /// Query sensor capabilities
    fn capabilities(&self) -> SensorCapabilities;

    /// Start sensor capture at the given rate
    fn start(&mut self, rate: CaptureRate) -> Result<(), SensorError>;

    /// Stop sensor capture
    fn stop(&mut self);

    /// Check if capture is currently active
    fn is_running(&self) -> bool;

    /// Change capture rate while running
    fn set_rate(&mut self, rate: CaptureRate) -> Result<(), SensorError>;
}

/// Factory trait for creating sensor backends (IoC pattern)
///
/// This allows injecting different backend implementations:
/// - Real platform backends (Android NDK, iOS CoreMotion)
/// - Mock backends for testing
pub trait BackendFactory: Send + Sync {
    /// Create a new sensor backend
    fn create(&self, tx: Sender<RawSample>) -> Result<Box<dyn SensorBackend>, SensorError>;
}

/// Default platform backend factory
///
/// Creates the appropriate backend for the current platform.
#[derive(Clone, Default)]
pub struct PlatformBackendFactory;

impl BackendFactory for PlatformBackendFactory {
    fn create(&self, tx: Sender<RawSample>) -> Result<Box<dyn SensorBackend>, SensorError> {
        #[cfg(target_os = "android")]
        {
            android::create_backend(tx)
        }
        #[cfg(target_os = "ios")]
        {
            ios::create_backend(tx)
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            // On non-mobile platforms, return error (use MockBackendFactory for tests)
            let _ = tx;
            Err(SensorError::NoPlatformSupport)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_platform_factory_on_desktop() {
        let (tx, _rx) = crossbeam_channel::bounded(10);
        let factory = PlatformBackendFactory;

        // On desktop, should return NoPlatformSupport
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            let result = factory.create(tx);
            assert!(matches!(result, Err(SensorError::NoPlatformSupport)));
        }
    }
}

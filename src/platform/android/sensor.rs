//! Android NDK sensor implementation.
//!
//! Uses ASensorManager and ASensorEventQueue for sensor access.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::platform::SensorBackend;
use crate::types::{CaptureRate, Platform, RawSample, SensorCapabilities, SensorError};

/// Android sensor backend
pub struct AndroidSensorBackend {
    sample_tx: Sender<RawSample>,
    running: Arc<AtomicBool>,
    seq: Arc<AtomicU64>,
    capabilities: SensorCapabilities,
}

impl AndroidSensorBackend {
    pub fn new(sample_tx: Sender<RawSample>) -> Result<Self, SensorError> {
        // TODO: Initialize NDK sensor manager and query capabilities
        let capabilities = SensorCapabilities {
            platform: Platform::Android,
            accel_max_hz: 500.0, // Typical Android max
            accel_resolution: 0.001,
            has_gyro: true, // Will be queried from device
            gyro_max_hz: Some(500.0),
            has_device_motion: false,
            has_direct_channel: false, // Will be queried
            direct_channel_max_hz: None,
            fifo_size: None,
            ios_version: None,
            has_headphone_motion: false,
            has_absolute_altitude: false,
        };

        Ok(Self {
            sample_tx,
            running: Arc::new(AtomicBool::new(false)),
            seq: Arc::new(AtomicU64::new(0)),
            capabilities,
        })
    }
}

impl SensorBackend for AndroidSensorBackend {
    fn capabilities(&self) -> SensorCapabilities {
        self.capabilities.clone()
    }

    fn start(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        if self.running.load(Ordering::Acquire) {
            return Err(SensorError::AlreadyRunning);
        }

        // TODO: Start NDK sensor event queue with rate.to_delay_us()
        self.running.store(true, Ordering::Release);
        self.seq.store(0, Ordering::Release);

        Ok(())
    }

    fn stop(&mut self) {
        if self.running.load(Ordering::Acquire) {
            // TODO: Stop NDK sensor event queue
            self.running.store(false, Ordering::Release);
        }
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn set_rate(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        if !self.running.load(Ordering::Acquire) {
            return Err(SensorError::NotRunning);
        }

        // TODO: Update NDK sensor rate
        Ok(())
    }
}

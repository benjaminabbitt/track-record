//! iOS CoreMotion sensor implementation using objc2.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::platform::SensorBackend;
use crate::types::{CaptureRate, Platform, RawSample, SensorCapabilities, SensorError};

use super::version::ios_version;

/// iOS sensor backend using CoreMotion
pub struct IosSensorBackend {
    sample_tx: Sender<RawSample>,
    running: Arc<AtomicBool>,
    seq: Arc<AtomicU64>,
    capabilities: SensorCapabilities,
}

impl IosSensorBackend {
    pub fn new(sample_tx: Sender<RawSample>) -> Result<Self, SensorError> {
        // TODO: Initialize CMMotionManager using objc2
        // manager = CMMotionManager::new()
        // if !manager.isAccelerometerAvailable() { return Err(SensorError::NoAccelerometer) }

        let version = ios_version();
        let version_str = format!("{}.{}.{}", version.0, version.1, version.2);

        let capabilities = SensorCapabilities {
            platform: Platform::Ios,
            accel_max_hz: 100.0, // iOS hardware limit
            accel_resolution: 0.001,
            has_gyro: true, // Will be queried from CMMotionManager
            gyro_max_hz: Some(100.0),
            has_device_motion: true,
            has_direct_channel: false,
            direct_channel_max_hz: None,
            fifo_size: None,
            ios_version: Some(version_str),
            has_headphone_motion: version.0 >= 17,
            has_absolute_altitude: version.0 >= 15,
        };

        Ok(Self {
            sample_tx,
            running: Arc::new(AtomicBool::new(false)),
            seq: Arc::new(AtomicU64::new(0)),
            capabilities,
        })
    }
}

impl SensorBackend for IosSensorBackend {
    fn capabilities(&self) -> SensorCapabilities {
        self.capabilities.clone()
    }

    fn start(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        if self.running.load(Ordering::Acquire) {
            return Err(SensorError::AlreadyRunning);
        }

        // iOS caps at 100Hz regardless of request
        let _interval = 1.0 / rate.nominal_hz().min(100.0) as f64;

        // TODO: Start CoreMotion updates
        // manager.setAccelerometerUpdateInterval(interval)
        // manager.startAccelerometerUpdatesToQueue_withHandler(queue, block)

        self.running.store(true, Ordering::Release);
        self.seq.store(0, Ordering::Release);

        Ok(())
    }

    fn stop(&mut self) {
        if self.running.load(Ordering::Acquire) {
            // TODO: Stop CoreMotion updates
            // manager.stopAccelerometerUpdates()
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

        let _interval = 1.0 / rate.nominal_hz().min(100.0) as f64;
        // TODO: Update CoreMotion interval
        // manager.setAccelerometerUpdateInterval(interval)

        Ok(())
    }
}

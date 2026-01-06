//! Mock sensor backend for testing.
//!
//! Provides configurable mock implementations that can simulate:
//! - Normal sensor data streams
//! - Ride patterns (idle → motion → ride → complete)
//! - Error conditions
//! - Various sample rates

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::Sender;

use crate::platform::{BackendFactory, SensorBackend};
use crate::types::{CaptureRate, Platform, RawSample, SensorCapabilities, SensorError};

/// Gravity constant
const G: f32 = 9.80665;

/// Mock sensor configuration
#[derive(Clone, Debug)]
pub struct MockConfig {
    /// Simulated sensor capabilities
    pub capabilities: SensorCapabilities,
    /// Pattern to generate
    pub pattern: MockPattern,
    /// Add random jitter to timestamps (ns)
    pub jitter_ns: i64,
    /// Simulate sample drops (0.0 = none, 1.0 = all)
    pub drop_rate: f32,
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            capabilities: SensorCapabilities {
                platform: Platform::Android,
                accel_max_hz: 500.0,
                accel_resolution: 0.001,
                has_gyro: true,
                gyro_max_hz: Some(500.0),
                has_device_motion: false,
                has_direct_channel: false,
                direct_channel_max_hz: None,
                fifo_size: None,
                ios_version: None,
                has_headphone_motion: false,
                has_absolute_altitude: false,
            },
            pattern: MockPattern::Stationary,
            jitter_ns: 0,
            drop_rate: 0.0,
        }
    }
}

/// Sample generation patterns
#[derive(Clone)]
pub enum MockPattern {
    /// Stationary device (1g on Z axis)
    Stationary,
    /// Constant G value
    Constant { g: f32 },
    /// Sinusoidal oscillation
    Sine { amplitude_g: f32, frequency_hz: f32 },
    /// Simulated roller coaster ride
    RollerCoaster {
        /// Duration of idle before ride (ms)
        idle_before_ms: u64,
        /// Duration of ride (ms)
        ride_duration_ms: u64,
        /// Duration of idle after ride (ms)
        idle_after_ms: u64,
    },
    /// Custom sample sequence
    Custom { samples: Vec<RawSample> },
    /// Generate samples from a closure
    Generator(Arc<dyn Fn(u64, i64) -> RawSample + Send + Sync>),
}

impl std::fmt::Debug for MockPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MockPattern::Stationary => write!(f, "Stationary"),
            MockPattern::Constant { g } => write!(f, "Constant {{ g: {} }}", g),
            MockPattern::Sine { amplitude_g, frequency_hz } => {
                write!(f, "Sine {{ amplitude_g: {}, frequency_hz: {} }}", amplitude_g, frequency_hz)
            }
            MockPattern::RollerCoaster { idle_before_ms, ride_duration_ms, idle_after_ms } => {
                write!(f, "RollerCoaster {{ idle_before_ms: {}, ride_duration_ms: {}, idle_after_ms: {} }}",
                    idle_before_ms, ride_duration_ms, idle_after_ms)
            }
            MockPattern::Custom { samples } => write!(f, "Custom {{ samples: {} }}", samples.len()),
            MockPattern::Generator(_) => write!(f, "Generator(<fn>)"),
        }
    }
}

/// Mock sensor backend
pub struct MockSensorBackend {
    config: MockConfig,
    sample_tx: Sender<RawSample>,
    running: Arc<AtomicBool>,
    seq: Arc<AtomicU64>,
    rate: CaptureRate,
    thread_handle: Option<JoinHandle<()>>,
}

impl MockSensorBackend {
    pub fn new(config: MockConfig, sample_tx: Sender<RawSample>) -> Self {
        Self {
            config,
            sample_tx,
            running: Arc::new(AtomicBool::new(false)),
            seq: Arc::new(AtomicU64::new(0)),
            rate: CaptureRate::Standard,
            thread_handle: None,
        }
    }

    #[allow(dead_code)]
    fn generate_sample(&self, seq: u64, timestamp_ns: i64) -> RawSample {
        match &self.config.pattern {
            MockPattern::Stationary => RawSample {
                seq,
                sensor_ns: timestamp_ns,
                system_ns: timestamp_ns,
                ax: 0.0,
                ay: 0.0,
                az: G,
                gx: 0.0,
                gy: 0.0,
                gz: 0.0,
            },

            MockPattern::Constant { g } => RawSample {
                seq,
                sensor_ns: timestamp_ns,
                system_ns: timestamp_ns,
                ax: 0.0,
                ay: 0.0,
                az: g * G,
                gx: 0.0,
                gy: 0.0,
                gz: 0.0,
            },

            MockPattern::Sine {
                amplitude_g,
                frequency_hz,
            } => {
                let t = timestamp_ns as f64 / 1e9;
                let phase = 2.0 * std::f64::consts::PI * (*frequency_hz as f64) * t;
                let g_value = 1.0 + (*amplitude_g as f64) * phase.sin();

                RawSample {
                    seq,
                    sensor_ns: timestamp_ns,
                    system_ns: timestamp_ns,
                    ax: 0.0,
                    ay: 0.0,
                    az: (g_value * G as f64) as f32,
                    gx: 0.0,
                    gy: 0.0,
                    gz: 0.0,
                }
            }

            MockPattern::RollerCoaster {
                idle_before_ms,
                ride_duration_ms,
                idle_after_ms,
            } => {
                let time_ms = (timestamp_ns / 1_000_000) as u64;
                let ride_start = *idle_before_ms;
                let ride_end = ride_start + *ride_duration_ms;
                let total_duration = ride_end + *idle_after_ms;

                let time_in_cycle = time_ms % total_duration;

                let (ax, ay, az) = if time_in_cycle < ride_start {
                    // Idle before
                    (0.0, 0.0, G)
                } else if time_in_cycle < ride_end {
                    // During ride - simulate various forces
                    let ride_progress =
                        (time_in_cycle - ride_start) as f32 / *ride_duration_ms as f32;

                    // Simulate: lift hill → drop → loop → brakes
                    let phase = ride_progress * 4.0;
                    let (g_vert, g_lat) = if phase < 1.0 {
                        // Lift hill: slight positive G
                        (1.1 + 0.1 * phase, 0.0)
                    } else if phase < 1.5 {
                        // Drop: near zero G
                        (0.2, 0.0)
                    } else if phase < 2.5 {
                        // Loop: high positive G with lateral
                        let loop_phase = (phase - 1.5) * std::f32::consts::PI;
                        (2.5 + 1.5 * loop_phase.sin(), 0.8 * loop_phase.cos())
                    } else if phase < 3.5 {
                        // Elements: varying G
                        let elem_phase = (phase - 2.5) * 2.0 * std::f32::consts::PI;
                        (1.0 + 0.5 * elem_phase.sin(), 0.3 * elem_phase.cos())
                    } else {
                        // Brakes: deceleration
                        (1.2, 0.0)
                    };

                    (g_lat * G, 0.0, g_vert * G)
                } else {
                    // Idle after
                    (0.0, 0.0, G)
                };

                RawSample {
                    seq,
                    sensor_ns: timestamp_ns,
                    system_ns: timestamp_ns,
                    ax,
                    ay,
                    az,
                    gx: 0.0,
                    gy: 0.0,
                    gz: 0.0,
                }
            }

            MockPattern::Custom { samples } => {
                if samples.is_empty() {
                    RawSample {
                        seq,
                        sensor_ns: timestamp_ns,
                        system_ns: timestamp_ns,
                        ax: 0.0,
                        ay: 0.0,
                        az: G,
                        gx: f32::NAN,
                        gy: f32::NAN,
                        gz: f32::NAN,
                    }
                } else {
                    let idx = (seq as usize) % samples.len();
                    let mut sample = samples[idx].clone();
                    sample.seq = seq;
                    sample.sensor_ns = timestamp_ns;
                    sample.system_ns = timestamp_ns;
                    sample
                }
            }

            MockPattern::Generator(gen) => gen(seq, timestamp_ns),
        }
    }
}

impl SensorBackend for MockSensorBackend {
    fn capabilities(&self) -> SensorCapabilities {
        self.config.capabilities.clone()
    }

    fn start(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        if self.running.load(Ordering::Acquire) {
            return Err(SensorError::AlreadyRunning);
        }

        self.rate = rate;
        self.running.store(true, Ordering::Release);
        self.seq.store(0, Ordering::Release);

        let running = Arc::clone(&self.running);
        let seq = Arc::clone(&self.seq);
        let tx = self.sample_tx.clone();
        let interval_us = rate.to_delay_us() as u64;
        let config = self.config.clone();

        // Spawn sample generation thread
        let handle = thread::Builder::new()
            .name("mock-sensor".to_string())
            .spawn(move || {
                let start = std::time::Instant::now();
                let mut last_sample_time = start;

                while running.load(Ordering::Acquire) {
                    let now = std::time::Instant::now();
                    let elapsed = now.duration_since(last_sample_time);

                    if elapsed >= Duration::from_micros(interval_us) {
                        let seq_num = seq.fetch_add(1, Ordering::Relaxed);
                        let timestamp_ns = start.elapsed().as_nanos() as i64;

                        // Apply jitter
                        let jittered_ns = if config.jitter_ns > 0 {
                            let jitter = (seq_num as i64 % config.jitter_ns) - config.jitter_ns / 2;
                            timestamp_ns + jitter
                        } else {
                            timestamp_ns
                        };

                        // Check for simulated drop
                        let should_drop = config.drop_rate > 0.0
                            && (seq_num as f32 * 0.1).sin().abs() < config.drop_rate;

                        if !should_drop {
                            // Create mock backend temporarily to generate sample
                            let sample = match &config.pattern {
                                MockPattern::Stationary => RawSample {
                                    seq: seq_num,
                                    sensor_ns: jittered_ns,
                                    system_ns: jittered_ns,
                                    ax: 0.0,
                                    ay: 0.0,
                                    az: G,
                                    gx: 0.0,
                                    gy: 0.0,
                                    gz: 0.0,
                                },
                                MockPattern::Constant { g } => RawSample {
                                    seq: seq_num,
                                    sensor_ns: jittered_ns,
                                    system_ns: jittered_ns,
                                    ax: 0.0,
                                    ay: 0.0,
                                    az: g * G,
                                    gx: 0.0,
                                    gy: 0.0,
                                    gz: 0.0,
                                },
                                MockPattern::Sine { amplitude_g, frequency_hz } => {
                                    let t = jittered_ns as f64 / 1e9;
                                    let phase = 2.0 * std::f64::consts::PI * (*frequency_hz as f64) * t;
                                    let g_value = 1.0 + (*amplitude_g as f64) * phase.sin();
                                    RawSample {
                                        seq: seq_num,
                                        sensor_ns: jittered_ns,
                                        system_ns: jittered_ns,
                                        ax: 0.0,
                                        ay: 0.0,
                                        az: (g_value * G as f64) as f32,
                                        gx: 0.0,
                                        gy: 0.0,
                                        gz: 0.0,
                                    }
                                },
                                MockPattern::RollerCoaster { idle_before_ms, ride_duration_ms, idle_after_ms } => {
                                    let time_ms = (jittered_ns / 1_000_000) as u64;
                                    let ride_start = *idle_before_ms;
                                    let ride_end = ride_start + *ride_duration_ms;
                                    let total_duration = ride_end + *idle_after_ms;
                                    let time_in_cycle = time_ms % total_duration;

                                    let (ax, ay, az) = if time_in_cycle < ride_start {
                                        (0.0, 0.0, G)
                                    } else if time_in_cycle < ride_end {
                                        let ride_progress = (time_in_cycle - ride_start) as f32 / *ride_duration_ms as f32;
                                        let phase = ride_progress * 4.0;
                                        let (g_vert, g_lat) = if phase < 1.0 {
                                            (1.1 + 0.1 * phase, 0.0)
                                        } else if phase < 1.5 {
                                            (0.2, 0.0)
                                        } else if phase < 2.5 {
                                            let loop_phase = (phase - 1.5) * std::f32::consts::PI;
                                            (2.5 + 1.5 * loop_phase.sin(), 0.8 * loop_phase.cos())
                                        } else if phase < 3.5 {
                                            let elem_phase = (phase - 2.5) * 2.0 * std::f32::consts::PI;
                                            (1.0 + 0.5 * elem_phase.sin(), 0.3 * elem_phase.cos())
                                        } else {
                                            (1.2, 0.0)
                                        };
                                        (g_lat * G, 0.0, g_vert * G)
                                    } else {
                                        (0.0, 0.0, G)
                                    };
                                    RawSample {
                                        seq: seq_num,
                                        sensor_ns: jittered_ns,
                                        system_ns: jittered_ns,
                                        ax, ay, az,
                                        gx: 0.0, gy: 0.0, gz: 0.0,
                                    }
                                },
                                MockPattern::Custom { samples } => {
                                    if samples.is_empty() {
                                        RawSample {
                                            seq: seq_num,
                                            sensor_ns: jittered_ns,
                                            system_ns: jittered_ns,
                                            ax: 0.0, ay: 0.0, az: G,
                                            gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
                                        }
                                    } else {
                                        let idx = (seq_num as usize) % samples.len();
                                        let mut sample = samples[idx].clone();
                                        sample.seq = seq_num;
                                        sample.sensor_ns = jittered_ns;
                                        sample.system_ns = jittered_ns;
                                        sample
                                    }
                                },
                                MockPattern::Generator(gen) => gen(seq_num, jittered_ns),
                            };

                            let _ = tx.try_send(sample);
                        }

                        last_sample_time = now;
                    }

                    // Sleep briefly to avoid busy-waiting
                    thread::sleep(Duration::from_micros(100));
                }
            })
            .ok();

        self.thread_handle = handle;
        Ok(())
    }

    fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn set_rate(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        if !self.is_running() {
            return Err(SensorError::NotRunning);
        }
        self.rate = rate;
        // Note: In a real impl, we'd signal the thread to change rate
        Ok(())
    }
}

impl Drop for MockSensorBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Factory for creating mock backends
#[derive(Clone)]
pub struct MockBackendFactory {
    config: MockConfig,
}

impl MockBackendFactory {
    pub fn new(config: MockConfig) -> Self {
        Self { config }
    }

    /// Create factory with stationary pattern
    pub fn stationary() -> Self {
        Self::new(MockConfig::default())
    }

    /// Create factory with roller coaster pattern
    pub fn roller_coaster(idle_before_ms: u64, ride_duration_ms: u64, idle_after_ms: u64) -> Self {
        Self::new(MockConfig {
            pattern: MockPattern::RollerCoaster {
                idle_before_ms,
                ride_duration_ms,
                idle_after_ms,
            },
            ..Default::default()
        })
    }

    /// Create factory with constant G
    pub fn constant_g(g: f32) -> Self {
        Self::new(MockConfig {
            pattern: MockPattern::Constant { g },
            ..Default::default()
        })
    }

    /// Create factory with sine wave pattern
    pub fn sine(amplitude_g: f32, frequency_hz: f32) -> Self {
        Self::new(MockConfig {
            pattern: MockPattern::Sine {
                amplitude_g,
                frequency_hz,
            },
            ..Default::default()
        })
    }
}

impl BackendFactory for MockBackendFactory {
    fn create(&self, tx: Sender<RawSample>) -> Result<Box<dyn SensorBackend>, SensorError> {
        Ok(Box::new(MockSensorBackend::new(self.config.clone(), tx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_mock_backend_stationary() {
        let (tx, rx) = crossbeam_channel::bounded(100);
        let mut backend = MockSensorBackend::new(MockConfig::default(), tx);

        backend.start(CaptureRate::Low).unwrap();
        thread::sleep(Duration::from_millis(100));
        backend.stop();

        let samples: Vec<_> = rx.try_iter().collect();
        assert!(!samples.is_empty(), "Should have received samples");

        // All samples should be ~1g on Z axis
        for sample in &samples {
            let g = (sample.ax.powi(2) + sample.ay.powi(2) + sample.az.powi(2)).sqrt() / G;
            assert!(
                (g - 1.0).abs() < 0.01,
                "Expected ~1g, got {}",
                g
            );
        }
    }

    #[test]
    fn test_mock_backend_constant_g() {
        let (tx, rx) = crossbeam_channel::bounded(100);
        let config = MockConfig {
            pattern: MockPattern::Constant { g: 2.5 },
            ..Default::default()
        };
        let mut backend = MockSensorBackend::new(config, tx);

        backend.start(CaptureRate::Low).unwrap();
        thread::sleep(Duration::from_millis(100));
        backend.stop();

        let samples: Vec<_> = rx.try_iter().collect();
        assert!(!samples.is_empty());

        for sample in &samples {
            let g = (sample.ax.powi(2) + sample.ay.powi(2) + sample.az.powi(2)).sqrt() / G;
            assert!(
                (g - 2.5).abs() < 0.01,
                "Expected 2.5g, got {}",
                g
            );
        }
    }

    #[test]
    fn test_mock_backend_factory() {
        let factory = MockBackendFactory::stationary();
        let (tx, _rx) = crossbeam_channel::bounded(10);

        let result = factory.create(tx);
        assert!(result.is_ok());
    }

    #[test]
    fn test_mock_backend_already_running() {
        let (tx, _rx) = crossbeam_channel::bounded(100);
        let mut backend = MockSensorBackend::new(MockConfig::default(), tx);

        backend.start(CaptureRate::Low).unwrap();
        let result = backend.start(CaptureRate::Low);
        assert!(matches!(result, Err(SensorError::AlreadyRunning)));

        backend.stop();
    }
}

//! Timestamp dejitter and correction.
//!
//! Handles timestamp irregularities from sensor hardware, applying
//! smoothing and gap detection to produce consistent timing.

use crate::types::RawSample;

/// Processed sample with corrected timestamp
#[derive(Clone, Copy, Debug)]
pub struct ProcessedSample {
    /// Original raw sample
    pub raw: RawSample,
    /// Corrected timestamp in nanoseconds
    pub corrected_ns: i64,
    /// Estimated jitter in nanoseconds
    pub jitter_ns: i64,
    /// True if a timing gap was detected before this sample
    pub gap_detected: bool,
}

/// Dejitter processor configuration
pub struct DejitterConfig {
    /// Expected sample interval in nanoseconds
    pub expected_interval_ns: i64,
    /// Maximum allowed jitter before correction (ns)
    pub max_jitter_ns: i64,
    /// Gap detection threshold (multiples of expected interval)
    pub gap_threshold_mult: f32,
}

impl Default for DejitterConfig {
    fn default() -> Self {
        Self {
            expected_interval_ns: 5_000_000, // 200 Hz default
            max_jitter_ns: 1_000_000,        // 1ms
            gap_threshold_mult: 2.0,
        }
    }
}

/// Dejitter processor state
pub struct Dejitter {
    config: DejitterConfig,
    last_sensor_ns: Option<i64>,
    last_corrected_ns: Option<i64>,
    drift_accumulator: i64,
}

impl Dejitter {
    pub fn new(config: DejitterConfig) -> Self {
        Self {
            config,
            last_sensor_ns: None,
            last_corrected_ns: None,
            drift_accumulator: 0,
        }
    }

    /// Set expected interval based on capture rate
    pub fn set_interval_ns(&mut self, interval_ns: i64) {
        self.config.expected_interval_ns = interval_ns;
    }

    /// Process a raw sample, returning corrected timestamp
    pub fn process(&mut self, sample: RawSample) -> ProcessedSample {
        let gap_detected;
        let mut jitter_ns;
        let corrected_ns;

        match (self.last_sensor_ns, self.last_corrected_ns) {
            (Some(last_sensor), Some(last_corrected)) => {
                let actual_interval = sample.sensor_ns - last_sensor;
                let expected = self.config.expected_interval_ns;

                // Detect gaps
                let gap_threshold =
                    (expected as f32 * self.config.gap_threshold_mult) as i64;
                gap_detected = actual_interval > gap_threshold;

                if gap_detected {
                    // After gap, reset to sensor timestamp
                    corrected_ns = sample.sensor_ns;
                    self.drift_accumulator = 0;
                } else {
                    // Calculate jitter
                    jitter_ns = actual_interval - expected;

                    // Accumulate drift for gradual correction
                    self.drift_accumulator += jitter_ns;

                    // Apply correction: expected interval + small drift adjustment
                    let drift_correction = self.drift_accumulator / 8; // Gradual
                    self.drift_accumulator -= drift_correction;

                    corrected_ns = last_corrected + expected + drift_correction;
                }

                jitter_ns = actual_interval - expected;
            }
            _ => {
                // First sample
                corrected_ns = sample.sensor_ns;
                jitter_ns = 0;
                gap_detected = false;
            }
        }

        self.last_sensor_ns = Some(sample.sensor_ns);
        self.last_corrected_ns = Some(corrected_ns);

        ProcessedSample {
            raw: sample,
            corrected_ns,
            jitter_ns,
            gap_detected,
        }
    }

    /// Reset state (call when capture restarts)
    pub fn reset(&mut self) {
        self.last_sensor_ns = None;
        self.last_corrected_ns = None;
        self.drift_accumulator = 0;
    }
}

impl Default for Dejitter {
    fn default() -> Self {
        Self::new(DejitterConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sample(seq: u64, sensor_ns: i64) -> RawSample {
        RawSample {
            seq,
            sensor_ns,
            system_ns: sensor_ns,
            ax: 0.0,
            ay: 0.0,
            az: 9.8,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        }
    }

    #[test]
    fn test_first_sample_passthrough() {
        let mut dejitter = Dejitter::default();
        let sample = make_sample(0, 1_000_000);
        let processed = dejitter.process(sample);

        assert_eq!(processed.corrected_ns, 1_000_000);
        assert!(!processed.gap_detected);
    }

    #[test]
    fn test_gap_detection() {
        let mut dejitter = Dejitter::new(DejitterConfig {
            expected_interval_ns: 5_000_000, // 5ms
            gap_threshold_mult: 2.0,
            ..Default::default()
        });

        // First sample
        dejitter.process(make_sample(0, 0));

        // Second sample with huge gap
        let processed = dejitter.process(make_sample(1, 100_000_000)); // 100ms later

        assert!(processed.gap_detected);
    }

    #[test]
    fn test_jitter_smoothing() {
        let mut dejitter = Dejitter::new(DejitterConfig {
            expected_interval_ns: 5_000_000,
            max_jitter_ns: 1_000_000,
            gap_threshold_mult: 2.0,
        });

        dejitter.process(make_sample(0, 0));

        // Sample with jitter (5.5ms instead of 5ms)
        let processed = dejitter.process(make_sample(1, 5_500_000));

        // Corrected timestamp should be closer to expected
        assert!(processed.corrected_ns < 5_500_000);
        assert!(processed.corrected_ns > 5_000_000);
    }
}

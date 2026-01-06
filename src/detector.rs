//! Ride detection state machine.
//!
//! Automatically detects ride boundaries based on motion patterns,
//! transitioning through states from idle to active capture to completion.

use crate::dejitter::ProcessedSample;
use crate::types::RideState;

/// Gravity constant in m/s^2
const GRAVITY_MS2: f32 = 9.80665;

/// Detector configuration
#[derive(Clone, Debug)]
pub struct DetectorConfig {
    /// Motion threshold to begin detecting (g)
    pub motion_threshold_g: f32,
    /// Time to confirm ride signature (ms)
    pub ride_confirm_ms: u32,
    /// Time of low motion before completing (ms)
    pub idle_timeout_ms: u32,
    /// Deceleration threshold for braking detection (g)
    pub brake_threshold_g: f32,
    /// Minimum ride duration to be valid (ms)
    pub min_ride_duration_ms: u32,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        Self {
            motion_threshold_g: 0.3,
            ride_confirm_ms: 2000,
            idle_timeout_ms: 5000,
            brake_threshold_g: 0.5,
            min_ride_duration_ms: 10000,
        }
    }
}

/// State transition event
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateEvent {
    /// State remained the same
    None,
    /// Transitioned to a new state
    Transition { from: RideState, to: RideState },
    /// Ride completed
    RideComplete,
}

/// Ride detector state machine
pub struct Detector {
    config: DetectorConfig,
    state: RideState,
    /// Timestamp when current state was entered (ns)
    state_entered_ns: i64,
    /// Timestamp when motion was last detected (ns)
    last_motion_ns: i64,
    /// Timestamp when ride started (ns)
    ride_start_ns: Option<i64>,
    /// Running statistics
    sample_count: u64,
    max_g: f32,
    min_g: f32,
}

impl Detector {
    pub fn new(config: DetectorConfig) -> Self {
        Self {
            config,
            state: RideState::Idle,
            state_entered_ns: 0,
            last_motion_ns: 0,
            ride_start_ns: None,
            sample_count: 0,
            max_g: 1.0,
            min_g: 1.0,
        }
    }

    /// Current state
    pub fn state(&self) -> RideState {
        self.state
    }

    /// Sample count since ride started
    pub fn sample_count(&self) -> u64 {
        self.sample_count
    }

    /// Maximum G recorded
    pub fn max_g(&self) -> f32 {
        self.max_g
    }

    /// Minimum G recorded
    pub fn min_g(&self) -> f32 {
        self.min_g
    }

    /// Ride start timestamp
    pub fn ride_start_ns(&self) -> Option<i64> {
        self.ride_start_ns
    }

    /// Process a sample and return any state event
    pub fn process(&mut self, sample: &ProcessedSample) -> StateEvent {
        let g_total = self.calculate_g_total(sample);
        let g_deviation = (g_total - 1.0).abs();
        let timestamp_ns = sample.corrected_ns;

        // Update statistics if in active state
        if matches!(self.state, RideState::Active | RideState::Braking) {
            self.sample_count += 1;
            self.max_g = self.max_g.max(g_total);
            self.min_g = self.min_g.min(g_total);
        }

        // Check for motion
        let has_motion = g_deviation > self.config.motion_threshold_g;
        if has_motion {
            self.last_motion_ns = timestamp_ns;
        }

        // State machine transitions
        let new_state = match self.state {
            RideState::Idle => {
                if has_motion {
                    RideState::Detecting
                } else {
                    RideState::Idle
                }
            }

            RideState::Detecting => {
                let time_in_state_ms = self.time_in_state_ms(timestamp_ns);
                let time_since_motion_ms = self.time_since_motion_ms(timestamp_ns);

                if time_since_motion_ms > self.config.idle_timeout_ms as i64 {
                    // False positive, return to idle
                    RideState::Idle
                } else if time_in_state_ms > self.config.ride_confirm_ms as i64 && has_motion {
                    // Confirmed ride signature
                    RideState::Active
                } else {
                    RideState::Detecting
                }
            }

            RideState::Active => {
                let time_since_motion_ms = self.time_since_motion_ms(timestamp_ns);

                if time_since_motion_ms > self.config.idle_timeout_ms as i64 {
                    RideState::Complete
                } else if g_deviation < self.config.brake_threshold_g
                    && self.is_decelerating(sample)
                {
                    RideState::Braking
                } else {
                    RideState::Active
                }
            }

            RideState::Braking => {
                let time_since_motion_ms = self.time_since_motion_ms(timestamp_ns);

                if time_since_motion_ms > self.config.idle_timeout_ms as i64 {
                    RideState::Complete
                } else if has_motion && g_deviation > self.config.brake_threshold_g {
                    RideState::Active
                } else {
                    RideState::Braking
                }
            }

            RideState::Complete => {
                // Will be reset externally after session finalization
                RideState::Complete
            }
        };

        // Handle state transition
        if new_state != self.state {
            let from = self.state;
            let to = new_state;

            // Update state
            self.state = new_state;
            self.state_entered_ns = timestamp_ns;

            // Handle specific transitions
            match (from, to) {
                (RideState::Detecting, RideState::Active) => {
                    // Ride started
                    self.ride_start_ns = Some(timestamp_ns);
                    self.sample_count = 0;
                    self.max_g = 1.0;
                    self.min_g = 1.0;
                }
                (_, RideState::Complete) => {
                    return StateEvent::RideComplete;
                }
                (_, RideState::Idle) => {
                    // Reset ride data on return to idle
                    self.ride_start_ns = None;
                    self.sample_count = 0;
                }
                _ => {}
            }

            StateEvent::Transition { from, to }
        } else {
            StateEvent::None
        }
    }

    /// Reset to idle state
    pub fn reset(&mut self) {
        self.state = RideState::Idle;
        self.state_entered_ns = 0;
        self.last_motion_ns = 0;
        self.ride_start_ns = None;
        self.sample_count = 0;
        self.max_g = 1.0;
        self.min_g = 1.0;
    }

    /// Calculate total G force from sample
    fn calculate_g_total(&self, sample: &ProcessedSample) -> f32 {
        let ax = sample.raw.ax;
        let ay = sample.raw.ay;
        let az = sample.raw.az;
        (ax * ax + ay * ay + az * az).sqrt() / GRAVITY_MS2
    }

    /// Time in current state (ms)
    fn time_in_state_ms(&self, current_ns: i64) -> i64 {
        (current_ns - self.state_entered_ns) / 1_000_000
    }

    /// Time since last motion detected (ms)
    fn time_since_motion_ms(&self, current_ns: i64) -> i64 {
        (current_ns - self.last_motion_ns) / 1_000_000
    }

    /// Check if currently decelerating (simplified)
    fn is_decelerating(&self, _sample: &ProcessedSample) -> bool {
        // TODO: Implement proper deceleration detection using sample history
        false
    }
}

impl Default for Detector {
    fn default() -> Self {
        Self::new(DetectorConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::RawSample;

    fn make_processed(g: f32, timestamp_ns: i64) -> ProcessedSample {
        let accel = g * GRAVITY_MS2;
        ProcessedSample {
            raw: RawSample {
                seq: 0,
                sensor_ns: timestamp_ns,
                system_ns: timestamp_ns,
                ax: 0.0,
                ay: 0.0,
                az: accel,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            },
            corrected_ns: timestamp_ns,
            jitter_ns: 0,
            gap_detected: false,
        }
    }

    #[test]
    fn test_initial_state() {
        let detector = Detector::default();
        assert_eq!(detector.state(), RideState::Idle);
    }

    #[test]
    fn test_idle_to_detecting() {
        let mut detector = Detector::default();

        // 1g (stationary) - should stay idle
        let event = detector.process(&make_processed(1.0, 0));
        assert_eq!(event, StateEvent::None);
        assert_eq!(detector.state(), RideState::Idle);

        // 1.5g (motion) - should transition to detecting
        let event = detector.process(&make_processed(1.5, 1_000_000));
        assert!(matches!(event, StateEvent::Transition { from: RideState::Idle, to: RideState::Detecting }));
        assert_eq!(detector.state(), RideState::Detecting);
    }

    #[test]
    fn test_detecting_to_idle_timeout() {
        let mut detector = Detector::new(DetectorConfig {
            idle_timeout_ms: 100,
            ..Default::default()
        });

        // Trigger detecting
        detector.process(&make_processed(1.5, 0));
        assert_eq!(detector.state(), RideState::Detecting);

        // Wait without motion
        let event = detector.process(&make_processed(1.0, 200_000_000)); // 200ms later
        assert!(matches!(event, StateEvent::Transition { from: RideState::Detecting, to: RideState::Idle }));
    }
}

//! Signal processing utilities.
//!
//! Analysis functions for sensor data including filtering,
//! peak detection, and segment classification.

use crate::types::{PeakMoment, PeakType, RawSample, RideSegment, SegmentType};

/// Gravity constant
const G: f32 = 9.80665;

/// Calculate total G from a sample
#[inline]
pub fn g_total(sample: &RawSample) -> f32 {
    (sample.ax * sample.ax + sample.ay * sample.ay + sample.az * sample.az).sqrt() / G
}

/// Calculate vertical G (assuming Z-axis is vertical)
#[inline]
pub fn g_vertical(sample: &RawSample) -> f32 {
    sample.az / G
}

/// Calculate lateral G (X-Y plane)
#[inline]
pub fn g_lateral(sample: &RawSample) -> f32 {
    (sample.ax * sample.ax + sample.ay * sample.ay).sqrt() / G
}

/// Simple moving average filter
pub struct MovingAverage {
    buffer: Vec<f32>,
    index: usize,
    sum: f32,
    full: bool,
}

impl MovingAverage {
    pub fn new(window_size: usize) -> Self {
        Self {
            buffer: vec![0.0; window_size],
            index: 0,
            sum: 0.0,
            full: false,
        }
    }

    pub fn push(&mut self, value: f32) -> f32 {
        self.sum -= self.buffer[self.index];
        self.sum += value;
        self.buffer[self.index] = value;
        self.index = (self.index + 1) % self.buffer.len();

        if self.index == 0 {
            self.full = true;
        }

        let count = if self.full {
            self.buffer.len()
        } else {
            self.index
        };

        self.sum / count as f32
    }

    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.index = 0;
        self.sum = 0.0;
        self.full = false;
    }
}

/// Find peak moments in sample data
pub fn find_peaks(samples: &[RawSample], start_ns: i64) -> Vec<PeakMoment> {
    if samples.is_empty() {
        return Vec::new();
    }

    let mut peaks = Vec::new();
    let mut max_pos = (0, 0.0f32);
    let mut max_neg = (0, f32::MAX);
    let mut max_lat = (0, 0.0f32);

    for (i, sample) in samples.iter().enumerate() {
        let g = g_total(sample);
        let lat = g_lateral(sample);

        if g > max_pos.1 {
            max_pos = (i, g);
        }
        if g < max_neg.1 {
            max_neg = (i, g);
        }
        if lat > max_lat.1 {
            max_lat = (i, lat);
        }
    }

    // Add significant peaks
    if max_pos.1 > 1.5 {
        peaks.push(PeakMoment {
            time_s: (samples[max_pos.0].sensor_ns - start_ns) as f32 / 1e9,
            g_value: max_pos.1,
            moment_type: PeakType::MaxPositive,
        });
    }

    if max_neg.1 < 0.5 {
        peaks.push(PeakMoment {
            time_s: (samples[max_neg.0].sensor_ns - start_ns) as f32 / 1e9,
            g_value: max_neg.1,
            moment_type: PeakType::MaxNegative,
        });
    }

    if max_lat.1 > 0.5 {
        peaks.push(PeakMoment {
            time_s: (samples[max_lat.0].sensor_ns - start_ns) as f32 / 1e9,
            g_value: max_lat.1,
            moment_type: PeakType::MaxLateral,
        });
    }

    peaks
}

/// Classify ride segments based on G patterns
pub fn classify_segments(samples: &[RawSample], start_ns: i64) -> Vec<RideSegment> {
    if samples.len() < 10 {
        return Vec::new();
    }

    let mut segments = Vec::new();
    let mut current_type = SegmentType::Element;
    let mut segment_start = 0;

    // Use smoothed G values for classification
    let mut smoother = MovingAverage::new(20);

    for (i, sample) in samples.iter().enumerate() {
        let g = smoother.push(g_total(sample));
        let vert = g_vertical(sample);

        let segment_type = if vert > 1.2 {
            // High positive vertical G - likely lift or element
            if g < 1.1 {
                SegmentType::Lift
            } else {
                SegmentType::Element
            }
        } else if vert < 0.3 {
            // Low/negative vertical G - drop or airtime
            SegmentType::Drop
        } else if g < 0.8 {
            // Low total G - braking
            SegmentType::Brake
        } else {
            SegmentType::Element
        };

        if segment_type != current_type {
            // Close previous segment
            if i > segment_start + 5 {
                // Minimum segment length
                segments.push(RideSegment {
                    start_s: (samples[segment_start].sensor_ns - start_ns) as f32 / 1e9,
                    end_s: (samples[i - 1].sensor_ns - start_ns) as f32 / 1e9,
                    segment_type: current_type,
                });
            }
            segment_start = i;
            current_type = segment_type;
        }
    }

    // Close final segment
    if samples.len() > segment_start + 5 {
        segments.push(RideSegment {
            start_s: (samples[segment_start].sensor_ns - start_ns) as f32 / 1e9,
            end_s: (samples[samples.len() - 1].sensor_ns - start_ns) as f32 / 1e9,
            segment_type: current_type,
        });
    }

    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_sample(ax: f32, ay: f32, az: f32) -> RawSample {
        RawSample {
            seq: 0,
            sensor_ns: 0,
            system_ns: 0,
            ax,
            ay,
            az,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        }
    }

    #[test]
    fn test_g_total_stationary() {
        let sample = make_sample(0.0, 0.0, G);
        let g = g_total(&sample);
        assert!((g - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_g_total_high() {
        let sample = make_sample(0.0, 0.0, 2.0 * G);
        let g = g_total(&sample);
        assert!((g - 2.0).abs() < 0.001);
    }

    #[test]
    fn test_moving_average() {
        let mut ma = MovingAverage::new(3);
        assert!((ma.push(1.0) - 1.0).abs() < 0.001);
        assert!((ma.push(2.0) - 1.5).abs() < 0.001);
        assert!((ma.push(3.0) - 2.0).abs() < 0.001);
        assert!((ma.push(4.0) - 3.0).abs() < 0.001); // (2+3+4)/3
    }
}

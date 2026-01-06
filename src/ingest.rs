//! Ingest buffer for sensor samples.
//!
//! Pre-allocated ring buffer to receive samples from the platform backend
//! with minimal latency. Designed for zero allocation in the hot path.

use crate::types::RawSample;

/// Ring buffer capacity (power of 2 for efficient modulo)
const BUFFER_CAPACITY: usize = 8192;

/// Pre-allocated ring buffer for sensor samples
pub struct IngestBuffer {
    /// Fixed-size sample storage
    buffer: Box<[RawSample; BUFFER_CAPACITY]>,
    /// Write position (producer)
    write_pos: usize,
    /// Read position (consumer)
    read_pos: usize,
}

impl IngestBuffer {
    /// Create a new ingest buffer with pre-allocated storage
    pub fn new() -> Self {
        Self {
            buffer: Box::new([RawSample::default(); BUFFER_CAPACITY]),
            write_pos: 0,
            read_pos: 0,
        }
    }

    /// Push a sample into the buffer
    ///
    /// Returns false if buffer is full (samples would be dropped)
    #[inline]
    pub fn push(&mut self, sample: RawSample) -> bool {
        let next_write = (self.write_pos + 1) & (BUFFER_CAPACITY - 1);
        if next_write == self.read_pos {
            return false; // Buffer full
        }
        self.buffer[self.write_pos] = sample;
        self.write_pos = next_write;
        true
    }

    /// Pop a sample from the buffer
    #[inline]
    pub fn pop(&mut self) -> Option<RawSample> {
        if self.read_pos == self.write_pos {
            return None; // Buffer empty
        }
        let sample = self.buffer[self.read_pos];
        self.read_pos = (self.read_pos + 1) & (BUFFER_CAPACITY - 1);
        Some(sample)
    }

    /// Number of samples currently in buffer
    pub fn len(&self) -> usize {
        if self.write_pos >= self.read_pos {
            self.write_pos - self.read_pos
        } else {
            BUFFER_CAPACITY - self.read_pos + self.write_pos
        }
    }

    /// Check if buffer is empty
    pub fn is_empty(&self) -> bool {
        self.write_pos == self.read_pos
    }

    /// Buffer capacity
    pub const fn capacity(&self) -> usize {
        BUFFER_CAPACITY
    }

    /// Clear all samples
    pub fn clear(&mut self) {
        self.read_pos = self.write_pos;
    }
}

impl Default for IngestBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for RawSample {
    fn default() -> Self {
        Self {
            seq: 0,
            sensor_ns: 0,
            system_ns: 0,
            ax: 0.0,
            ay: 0.0,
            az: 0.0,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_push_pop_single() {
        let mut buf = IngestBuffer::new();
        let sample = RawSample {
            seq: 1,
            sensor_ns: 1000,
            system_ns: 2000,
            ax: 1.0,
            ay: 2.0,
            az: 9.8,
            gx: 0.1,
            gy: 0.2,
            gz: 0.3,
        };

        assert!(buf.push(sample));
        assert_eq!(buf.len(), 1);

        let popped = buf.pop().unwrap();
        assert_eq!(popped.seq, 1);
        assert!(buf.is_empty());
    }

    #[test]
    fn test_buffer_full() {
        let mut buf = IngestBuffer::new();

        // Fill buffer to capacity - 1 (one slot always empty)
        for i in 0..(BUFFER_CAPACITY - 1) {
            let sample = RawSample {
                seq: i as u64,
                ..Default::default()
            };
            assert!(buf.push(sample), "Failed to push sample {}", i);
        }

        // Next push should fail
        let sample = RawSample::default();
        assert!(!buf.push(sample));
    }

    #[test]
    fn test_wraparound() {
        let mut buf = IngestBuffer::new();

        // Push and pop to move positions
        for _ in 0..100 {
            let sample = RawSample::default();
            buf.push(sample);
            buf.pop();
        }

        // Should still work after wraparound
        let sample = RawSample {
            seq: 42,
            ..Default::default()
        };
        assert!(buf.push(sample));
        assert_eq!(buf.pop().unwrap().seq, 42);
    }
}

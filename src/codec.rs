//! .trs file format codec.
//!
//! Encodes and decodes Track Record Session files with MessagePack header
//! and optionally compressed sample data.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::types::{CaptureRate, CodecError, RawSample, SessionMeta};

/// File magic bytes
const MAGIC: &[u8; 4] = b"TRS\0";

/// Current format version
const VERSION: u16 = 1;

/// Header structure (serialized with MessagePack)
#[derive(Debug, Serialize, Deserialize)]
struct FileHeader {
    id: String,
    started_at: i64,
    ended_at: i64,
    sample_count: u64,
    capture_rate: u8,
    has_gyro: bool,
    checksum: u32,
    compressed: bool,
}

/// Encoder for writing .trs files
pub struct Encoder<W: Write> {
    writer: W,
    samples: Vec<RawSample>,
    id: String,
    started_at: i64,
    capture_rate: CaptureRate,
    has_gyro: bool,
}

impl<W: Write> Encoder<W> {
    pub fn new(writer: W, id: String, capture_rate: CaptureRate) -> Self {
        Self {
            writer,
            samples: Vec::new(),
            id,
            started_at: 0,
            capture_rate,
            has_gyro: false,
        }
    }

    /// Set start timestamp
    pub fn set_started_at(&mut self, timestamp: i64) {
        self.started_at = timestamp;
    }

    /// Add a sample
    pub fn push_sample(&mut self, sample: RawSample) {
        if self.samples.is_empty() && self.started_at == 0 {
            self.started_at = sample.system_ns;
        }
        if !sample.gx.is_nan() {
            self.has_gyro = true;
        }
        self.samples.push(sample);
    }

    /// Finalize and write the file
    pub fn finish(mut self) -> Result<SessionMeta, CodecError> {
        let ended_at = self
            .samples
            .last()
            .map(|s| s.system_ns)
            .unwrap_or(self.started_at);

        // Calculate statistics
        let (max_g, min_g) = self.calculate_g_range();

        // Serialize samples
        let sample_bytes = self.serialize_samples()?;

        // Compress if beneficial
        let (data, compressed) = self.maybe_compress(&sample_bytes);

        // Calculate checksum
        let checksum = crc32fast::hash(&data);

        // Build header
        let header = FileHeader {
            id: self.id.clone(),
            started_at: self.started_at,
            ended_at,
            sample_count: self.samples.len() as u64,
            capture_rate: self.capture_rate as u8,
            has_gyro: self.has_gyro,
            checksum,
            compressed,
        };

        // Serialize header
        let header_bytes =
            rmp_serde::to_vec(&header).map_err(|e| CodecError::Io(e.to_string()))?;

        // Write file
        self.writer
            .write_all(MAGIC)
            .map_err(|e| CodecError::Io(e.to_string()))?;
        self.writer
            .write_all(&VERSION.to_le_bytes())
            .map_err(|e| CodecError::Io(e.to_string()))?;
        self.writer
            .write_all(&(header_bytes.len() as u32).to_le_bytes())
            .map_err(|e| CodecError::Io(e.to_string()))?;
        self.writer
            .write_all(&header_bytes)
            .map_err(|e| CodecError::Io(e.to_string()))?;
        self.writer
            .write_all(&data)
            .map_err(|e| CodecError::Io(e.to_string()))?;

        let duration_ms = ((ended_at - self.started_at) / 1_000_000) as u64;

        Ok(SessionMeta {
            id: self.id,
            started_at: self.started_at,
            ended_at,
            duration_ms,
            sample_count: self.samples.len() as u64,
            max_g,
            min_g,
            capture_rate: self.capture_rate,
            has_gyro: self.has_gyro,
        })
    }

    fn serialize_samples(&self) -> Result<Vec<u8>, CodecError> {
        rmp_serde::to_vec(&self.samples).map_err(|e| CodecError::Io(e.to_string()))
    }

    fn maybe_compress(&self, data: &[u8]) -> (Vec<u8>, bool) {
        let compressed = lz4_flex::compress_prepend_size(data);
        if compressed.len() < data.len() {
            (compressed, true)
        } else {
            (data.to_vec(), false)
        }
    }

    fn calculate_g_range(&self) -> (f32, f32) {
        const G: f32 = 9.80665;
        let mut max_g = 1.0f32;
        let mut min_g = 1.0f32;

        for s in &self.samples {
            let g = (s.ax * s.ax + s.ay * s.ay + s.az * s.az).sqrt() / G;
            max_g = max_g.max(g);
            min_g = min_g.min(g);
        }

        (max_g, min_g)
    }
}

/// Decoder for reading .trs files
pub struct Decoder<R: Read> {
    reader: R,
}

impl<R: Read> Decoder<R> {
    pub fn new(reader: R) -> Self {
        Self { reader }
    }

    /// Read only the metadata (fast, for list views)
    pub fn read_meta(&mut self) -> Result<SessionMeta, CodecError> {
        let header = self.read_header()?;

        let duration_ms = ((header.ended_at - header.started_at) / 1_000_000) as u64;
        let capture_rate =
            CaptureRate::from_discriminant(header.capture_rate).unwrap_or(CaptureRate::Standard);

        Ok(SessionMeta {
            id: header.id,
            started_at: header.started_at,
            ended_at: header.ended_at,
            duration_ms,
            sample_count: header.sample_count,
            max_g: 0.0, // Not stored in header, would need full read
            min_g: 0.0,
            capture_rate,
            has_gyro: header.has_gyro,
        })
    }

    /// Read full session data
    pub fn read_samples(&mut self) -> Result<(SessionMeta, Vec<RawSample>), CodecError> {
        let header = self.read_header()?;

        // Read remaining data
        let mut data = Vec::new();
        self.reader
            .read_to_end(&mut data)
            .map_err(|e| CodecError::Io(e.to_string()))?;

        // Verify checksum
        let checksum = crc32fast::hash(&data);
        if checksum != header.checksum {
            return Err(CodecError::ChecksumMismatch);
        }

        // Decompress if needed
        let sample_bytes = if header.compressed {
            lz4_flex::decompress_size_prepended(&data)
                .map_err(|_| CodecError::DecompressFailed)?
        } else {
            data
        };

        // Deserialize samples
        let samples: Vec<RawSample> =
            rmp_serde::from_slice(&sample_bytes).map_err(|_| CodecError::HeaderCorrupt)?;

        // Calculate stats
        let (max_g, min_g) = calculate_g_range(&samples);
        let duration_ms = ((header.ended_at - header.started_at) / 1_000_000) as u64;
        let capture_rate =
            CaptureRate::from_discriminant(header.capture_rate).unwrap_or(CaptureRate::Standard);

        let meta = SessionMeta {
            id: header.id,
            started_at: header.started_at,
            ended_at: header.ended_at,
            duration_ms,
            sample_count: header.sample_count,
            max_g,
            min_g,
            capture_rate,
            has_gyro: header.has_gyro,
        };

        Ok((meta, samples))
    }

    fn read_header(&mut self) -> Result<FileHeader, CodecError> {
        // Read magic
        let mut magic = [0u8; 4];
        self.reader
            .read_exact(&mut magic)
            .map_err(|e| CodecError::Io(e.to_string()))?;
        if &magic != MAGIC {
            return Err(CodecError::InvalidMagic);
        }

        // Read version
        let mut version_bytes = [0u8; 2];
        self.reader
            .read_exact(&mut version_bytes)
            .map_err(|e| CodecError::Io(e.to_string()))?;
        let version = u16::from_le_bytes(version_bytes);
        if version > VERSION {
            return Err(CodecError::UnsupportedVersion);
        }

        // Read header length
        let mut header_len_bytes = [0u8; 4];
        self.reader
            .read_exact(&mut header_len_bytes)
            .map_err(|e| CodecError::Io(e.to_string()))?;
        let header_len = u32::from_le_bytes(header_len_bytes) as usize;

        // Read header
        let mut header_bytes = vec![0u8; header_len];
        self.reader
            .read_exact(&mut header_bytes)
            .map_err(|e| CodecError::Io(e.to_string()))?;

        rmp_serde::from_slice(&header_bytes).map_err(|_| CodecError::HeaderCorrupt)
    }
}

fn calculate_g_range(samples: &[RawSample]) -> (f32, f32) {
    const G: f32 = 9.80665;
    let mut max_g = 1.0f32;
    let mut min_g = 1.0f32;

    for s in samples {
        let g = (s.ax * s.ax + s.ay * s.ay + s.az * s.az).sqrt() / G;
        max_g = max_g.max(g);
        min_g = min_g.min(g);
    }

    (max_g, min_g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_sample(seq: u64, timestamp_ns: i64, az: f32) -> RawSample {
        RawSample {
            seq,
            sensor_ns: timestamp_ns,
            system_ns: timestamp_ns,
            ax: 0.0,
            ay: 0.0,
            az,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        }
    }

    #[test]
    fn test_encode_decode_roundtrip() {
        let mut buffer = Vec::new();

        // Encode
        {
            let mut encoder =
                Encoder::new(&mut buffer, "test-session".to_string(), CaptureRate::Standard);
            encoder.push_sample(make_sample(0, 0, 9.8));
            encoder.push_sample(make_sample(1, 5_000_000, 15.0));
            encoder.push_sample(make_sample(2, 10_000_000, 5.0));
            let meta = encoder.finish().unwrap();

            assert_eq!(meta.sample_count, 3);
            assert_eq!(meta.id, "test-session");
        }

        // Decode
        {
            let mut decoder = Decoder::new(Cursor::new(&buffer));
            let (meta, samples) = decoder.read_samples().unwrap();

            assert_eq!(meta.sample_count, 3);
            assert_eq!(samples.len(), 3);
            assert_eq!(samples[0].seq, 0);
            assert_eq!(samples[1].seq, 1);
        }
    }

    #[test]
    fn test_invalid_magic() {
        let buffer = b"XXXX";
        let mut decoder = Decoder::new(Cursor::new(buffer));
        assert!(matches!(decoder.read_meta(), Err(CodecError::InvalidMagic)));
    }
}

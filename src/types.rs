//! Shared data structures for the Track Record sensor library.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::errmsg;

/// Raw sample from hardware sensor
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RawSample {
    /// Monotonic sequence number
    pub seq: u64,
    /// Sensor timestamp in nanoseconds
    pub sensor_ns: i64,
    /// System timestamp in nanoseconds (wall clock)
    pub system_ns: i64,
    /// Accelerometer X (m/s^2)
    pub ax: f32,
    /// Accelerometer Y (m/s^2)
    pub ay: f32,
    /// Accelerometer Z (m/s^2)
    pub az: f32,
    /// Gyroscope X (rad/s), NaN if unavailable
    pub gx: f32,
    /// Gyroscope Y (rad/s), NaN if unavailable
    pub gy: f32,
    /// Gyroscope Z (rad/s), NaN if unavailable
    pub gz: f32,
}

/// Ride detection state machine states
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, uniffi::Enum)]
pub enum RideState {
    #[default]
    Idle,
    Detecting,
    Active,
    Braking,
    Complete,
}

/// Capture rate presets
/// Discriminants spaced 16 apart for forward compatibility
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[repr(u8)]
pub enum CaptureRate {
    UltraLow = 0,   // 20 Hz
    Low = 16,       // 50 Hz
    #[default]
    Standard = 32,  // 200 Hz
    Maximum = 48,   // 800 Hz
}

impl CaptureRate {
    pub const fn to_delay_us(self) -> i32 {
        match self {
            CaptureRate::UltraLow => 50_000,
            CaptureRate::Low => 20_000,
            CaptureRate::Standard => 5_000,
            CaptureRate::Maximum => 1_250,
        }
    }

    pub const fn nominal_hz(self) -> f32 {
        match self {
            CaptureRate::UltraLow => 20.0,
            CaptureRate::Low => 50.0,
            CaptureRate::Standard => 200.0,
            CaptureRate::Maximum => 800.0,
        }
    }

    pub const fn from_discriminant(value: u8) -> Option<Self> {
        match value {
            0 => Some(CaptureRate::UltraLow),
            16 => Some(CaptureRate::Low),
            32 => Some(CaptureRate::Standard),
            48 => Some(CaptureRate::Maximum),
            _ => None,
        }
    }
}

/// Platform identifier
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Platform {
    Android,
    Ios,
}

/// Sensor capabilities detected at runtime
#[derive(Clone, Debug, uniffi::Record)]
pub struct SensorCapabilities {
    pub platform: Platform,
    pub accel_max_hz: f32,
    pub accel_resolution: f32,
    pub has_gyro: bool,
    pub gyro_max_hz: Option<f32>,
    pub has_device_motion: bool,

    // Android-specific
    pub has_direct_channel: bool,
    pub direct_channel_max_hz: Option<f32>,
    pub fifo_size: Option<u32>,

    // iOS-specific
    pub ios_version: Option<String>,
    pub has_headphone_motion: bool,
    pub has_absolute_altitude: bool,
}

/// Coordinate frame for export
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, uniffi::Enum)]
pub enum CoordinateFrame {
    #[default]
    Device,
    World,
}

/// Library configuration
#[derive(Clone, Debug, uniffi::Record)]
pub struct Config {
    /// Initial capture rate
    pub capture_rate: CaptureRate,
    /// Enable gyroscope if available
    pub enable_gyro: bool,
    /// Motion detection threshold (g)
    pub motion_threshold_g: f32,
    /// Ride signature confirmation time (ms)
    pub ride_confirm_ms: u32,
    /// Idle timeout after motion stops (ms)
    pub idle_timeout_ms: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            capture_rate: CaptureRate::Standard,
            enable_gyro: true,
            motion_threshold_g: 0.3,
            ride_confirm_ms: 2000,
            idle_timeout_ms: 5000,
        }
    }
}

/// Storage directory configuration
#[derive(Clone, Debug, uniffi::Record)]
pub struct StorageConfig {
    /// Directory for completed session files
    pub sessions_dir: String,
    /// Directory for in-progress capture (crash recovery)
    pub pending_dir: String,
    /// Directory for export output
    pub export_dir: String,
}

// ============================================================================
// Error Types
// ============================================================================

/// Sensor-related errors
#[derive(Debug, Error, uniffi::Error)]
pub enum SensorError {
    #[error("{}", errmsg::NO_ACCELEROMETER)]
    NoAccelerometer,
    #[error("{}", errmsg::NO_GYROSCOPE)]
    NoGyroscope,
    #[error("{}", errmsg::SENSOR_START_FAILED)]
    StartFailed,
    #[error("{}", errmsg::SENSOR_ALREADY_RUNNING)]
    AlreadyRunning,
    #[error("{}", errmsg::SENSOR_NOT_RUNNING)]
    NotRunning,
    #[error("{}", errmsg::INVALID_SAMPLE_RATE)]
    InvalidRate,
    #[error("{}", errmsg::CHANNEL_DISCONNECTED)]
    ChannelDisconnected,
    #[error("platform not supported")]
    NoPlatformSupport,
}

/// Codec-related errors
#[derive(Debug, Error, uniffi::Error)]
pub enum CodecError {
    #[error("{}", errmsg::CODEC_INVALID_MAGIC)]
    InvalidMagic,
    #[error("{}", errmsg::CODEC_VERSION_UNSUPPORTED)]
    UnsupportedVersion,
    #[error("{}", errmsg::CODEC_HEADER_CORRUPT)]
    HeaderCorrupt,
    #[error("{}", errmsg::CODEC_CHECKSUM_MISMATCH)]
    ChecksumMismatch,
    #[error("{}", errmsg::CODEC_DECOMPRESS_FAILED)]
    DecompressFailed,
    #[error("IO error: {0}")]
    Io(String),
}

/// Storage-related errors
#[derive(Debug, Error, uniffi::Error)]
pub enum StorageError {
    #[error("{}", errmsg::STORAGE_DIR_CREATE_FAILED)]
    DirCreateFailed,
    #[error("{}", errmsg::STORAGE_FILE_CREATE_FAILED)]
    FileCreateFailed,
    #[error("{}", errmsg::STORAGE_FILE_WRITE_FAILED)]
    WriteFailed,
    #[error("{}", errmsg::STORAGE_FILE_READ_FAILED)]
    ReadFailed,
    #[error("{}", errmsg::STORAGE_FILE_NOT_FOUND)]
    FileNotFound,
    #[error("IO error: {0}")]
    Io(String),
}

/// Export-related errors
#[derive(Debug, Error, uniffi::Error)]
pub enum ExportError {
    #[error("{}", errmsg::EXPORT_UNSUPPORTED_FORMAT)]
    UnsupportedFormat,
    #[error("{}", errmsg::EXPORT_WRITE_FAILED)]
    WriteFailed,
    #[error("codec error: {0}")]
    Codec(#[from] CodecError),
    #[error("IO error: {0}")]
    Io(String),
}

/// Initialization errors
#[derive(Debug, Error, uniffi::Error)]
pub enum InitError {
    #[error("{}", errmsg::INIT_ALREADY_INITIALIZED)]
    AlreadyInitialized,
    #[error("{}", errmsg::INIT_STORAGE_CONFIG_INVALID)]
    InvalidStorageConfig,
    #[error("sensor error: {0}")]
    Sensor(#[from] SensorError),
    #[error("storage error: {0}")]
    Storage(#[from] StorageError),
}

/// API verification errors (iOS)
#[derive(Debug, Error, uniffi::Error)]
pub enum ApiError {
    #[error("{}: {0}", errmsg::API_MISSING_CLASS)]
    MissingClass(String),
    #[error("{}: {class}.{selector}", errmsg::API_MISSING_SELECTOR)]
    MissingSelector { class: String, selector: String },
    #[error("{}: required {required}, found {actual}", errmsg::API_UNSUPPORTED_VERSION)]
    UnsupportedVersion { required: String, actual: String },
}

// ============================================================================
// Output Types
// ============================================================================

/// Session metadata (quick access without parsing full file)
#[derive(Clone, Debug, Serialize, Deserialize, uniffi::Record)]
pub struct SessionMeta {
    pub id: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub duration_ms: u64,
    pub sample_count: u64,
    pub max_g: f32,
    pub min_g: f32,
    pub capture_rate: CaptureRate,
    pub has_gyro: bool,
}

/// Completed session with file path
#[derive(Clone, Debug, uniffi::Record)]
pub struct CompletedSession {
    pub id: String,
    pub data_path: String,
    pub meta: SessionMeta,
}

/// Live sample for real-time display
#[derive(Clone, Debug, uniffi::Record)]
pub struct LiveSample {
    pub time_s: f32,
    pub g_total: f32,
    pub g_vertical: f32,
    pub g_lateral: f32,
    pub state: RideState,
    pub sample_count: u64,
}

/// Full session statistics
#[derive(Clone, Debug, uniffi::Record)]
pub struct SessionStats {
    pub meta: SessionMeta,
    pub max_vertical_g: f32,
    pub max_lateral_g: f32,
    pub peak_moments: Vec<PeakMoment>,
    pub segments: Vec<RideSegment>,
}

/// Peak moment in a session
#[derive(Clone, Debug, uniffi::Record)]
pub struct PeakMoment {
    pub time_s: f32,
    pub g_value: f32,
    pub moment_type: PeakType,
}

/// Type of peak moment
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PeakType {
    MaxPositive,
    MaxNegative,
    MaxLateral,
}

/// Ride segment classification
#[derive(Clone, Debug, uniffi::Record)]
pub struct RideSegment {
    pub start_s: f32,
    pub end_s: f32,
    pub segment_type: SegmentType,
}

/// Type of ride segment
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SegmentType {
    Lift,
    Drop,
    Element,
    Brake,
}

/// Export format options
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ExportFormat {
    Csv,
    CsvDecimated,
    Gpx,
    Json,
    Binary,
}

/// Export options
#[derive(Clone, Debug, uniffi::Record)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub include_raw_timestamps: bool,
    pub coordinate_frame: CoordinateFrame,
    pub location: Option<Location>,
}

/// Location for GPX export
#[derive(Clone, Debug, uniffi::Record)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
    pub name: Option<String>,
}

/// Export result
#[derive(Clone, Debug, uniffi::Record)]
pub struct ExportResult {
    pub path: String,
    pub size: u64,
    pub mime_type: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capture_rate_hz() {
        assert!((CaptureRate::UltraLow.nominal_hz() - 20.0).abs() < f32::EPSILON);
        assert!((CaptureRate::Low.nominal_hz() - 50.0).abs() < f32::EPSILON);
        assert!((CaptureRate::Standard.nominal_hz() - 200.0).abs() < f32::EPSILON);
        assert!((CaptureRate::Maximum.nominal_hz() - 800.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_capture_rate_discriminant_roundtrip() {
        for rate in [
            CaptureRate::UltraLow,
            CaptureRate::Low,
            CaptureRate::Standard,
            CaptureRate::Maximum,
        ] {
            let disc = rate as u8;
            assert_eq!(CaptureRate::from_discriminant(disc), Some(rate));
        }
    }

    #[test]
    fn test_invalid_discriminant() {
        assert_eq!(CaptureRate::from_discriminant(1), None);
        assert_eq!(CaptureRate::from_discriminant(255), None);
    }
}

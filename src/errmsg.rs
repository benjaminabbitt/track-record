//! Error message constants for consistent error reporting.

pub const NO_ACCELEROMETER: &str = "accelerometer not available on this device";
pub const NO_GYROSCOPE: &str = "gyroscope not available on this device";
pub const SENSOR_START_FAILED: &str = "failed to start sensor capture";
pub const SENSOR_ALREADY_RUNNING: &str = "sensor capture already running";
pub const SENSOR_NOT_RUNNING: &str = "sensor capture not running";
pub const INVALID_SAMPLE_RATE: &str = "invalid sample rate requested";
pub const CHANNEL_DISCONNECTED: &str = "sample channel disconnected";

pub const CODEC_INVALID_MAGIC: &str = "invalid file magic bytes";
pub const CODEC_VERSION_UNSUPPORTED: &str = "unsupported file format version";
pub const CODEC_HEADER_CORRUPT: &str = "corrupted file header";
pub const CODEC_CHECKSUM_MISMATCH: &str = "data checksum mismatch";
pub const CODEC_DECOMPRESS_FAILED: &str = "failed to decompress sample data";

pub const STORAGE_DIR_CREATE_FAILED: &str = "failed to create storage directory";
pub const STORAGE_FILE_CREATE_FAILED: &str = "failed to create session file";
pub const STORAGE_FILE_WRITE_FAILED: &str = "failed to write session data";
pub const STORAGE_FILE_READ_FAILED: &str = "failed to read session file";
pub const STORAGE_FILE_NOT_FOUND: &str = "session file not found";

pub const EXPORT_UNSUPPORTED_FORMAT: &str = "unsupported export format";
pub const EXPORT_WRITE_FAILED: &str = "failed to write export file";

pub const INIT_ALREADY_INITIALIZED: &str = "library already initialized";
pub const INIT_STORAGE_CONFIG_INVALID: &str = "invalid storage configuration";

pub const API_MISSING_CLASS: &str = "required platform class not found";
pub const API_MISSING_SELECTOR: &str = "required platform method not found";
pub const API_UNSUPPORTED_VERSION: &str = "platform version not supported";

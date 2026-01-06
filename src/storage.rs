//! File-based session storage.
//!
//! Writes sessions to disk during capture for crash recovery,
//! then moves to final location on completion.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use crate::codec::Encoder;
use crate::types::{
    CaptureRate, CompletedSession, RawSample, StorageConfig, StorageError,
};

/// Session writer for crash-resilient capture
pub struct SessionWriter {
    encoder: Option<Encoder<BufWriter<File>>>,
    pending_path: PathBuf,
    sessions_dir: PathBuf,
    session_id: String,
}

impl SessionWriter {
    /// Create a new session writer
    pub fn new(
        config: &StorageConfig,
        session_id: String,
        capture_rate: CaptureRate,
    ) -> Result<Self, StorageError> {
        // Ensure directories exist
        fs::create_dir_all(&config.pending_dir).map_err(|_| StorageError::DirCreateFailed)?;
        fs::create_dir_all(&config.sessions_dir).map_err(|_| StorageError::DirCreateFailed)?;

        let pending_path = Path::new(&config.pending_dir).join(format!("{}.trs.pending", session_id));
        let file = File::create(&pending_path).map_err(|_| StorageError::FileCreateFailed)?;
        let writer = BufWriter::new(file);
        let encoder = Encoder::new(writer, session_id.clone(), capture_rate);

        Ok(Self {
            encoder: Some(encoder),
            pending_path,
            sessions_dir: PathBuf::from(&config.sessions_dir),
            session_id,
        })
    }

    /// Write a sample
    pub fn write_sample(&mut self, sample: RawSample) -> Result<(), StorageError> {
        if let Some(encoder) = &mut self.encoder {
            encoder.push_sample(sample);
            Ok(())
        } else {
            Err(StorageError::WriteFailed)
        }
    }

    /// Finalize the session and move to completed location
    pub fn finish(mut self) -> Result<CompletedSession, StorageError> {
        let encoder = self.encoder.take().ok_or(StorageError::WriteFailed)?;

        let meta = encoder.finish().map_err(|_| StorageError::WriteFailed)?;

        // Move from pending to final location
        let final_path = self.sessions_dir.join(format!("{}.trs", self.session_id));
        fs::rename(&self.pending_path, &final_path).map_err(|_| StorageError::WriteFailed)?;

        Ok(CompletedSession {
            id: self.session_id.clone(),
            data_path: final_path.to_string_lossy().to_string(),
            meta,
        })
    }

    /// Abort the session (delete pending file)
    pub fn abort(self) {
        let _ = fs::remove_file(&self.pending_path);
    }
}

impl Drop for SessionWriter {
    fn drop(&mut self) {
        // If encoder still exists, session was not properly finished
        if self.encoder.is_some() {
            let _ = fs::remove_file(&self.pending_path);
        }
    }
}

/// Storage manager for session lifecycle
pub struct StorageManager {
    config: StorageConfig,
}

impl StorageManager {
    pub fn new(config: StorageConfig) -> Result<Self, StorageError> {
        // Validate and create directories
        fs::create_dir_all(&config.sessions_dir).map_err(|_| StorageError::DirCreateFailed)?;
        fs::create_dir_all(&config.pending_dir).map_err(|_| StorageError::DirCreateFailed)?;
        fs::create_dir_all(&config.export_dir).map_err(|_| StorageError::DirCreateFailed)?;

        Ok(Self { config })
    }

    /// Create a new session writer
    pub fn create_session(
        &self,
        session_id: String,
        capture_rate: CaptureRate,
    ) -> Result<SessionWriter, StorageError> {
        SessionWriter::new(&self.config, session_id, capture_rate)
    }

    /// List pending sessions (for crash recovery)
    pub fn list_pending(&self) -> Vec<PathBuf> {
        let pending_dir = Path::new(&self.config.pending_dir);
        if !pending_dir.exists() {
            return Vec::new();
        }

        fs::read_dir(pending_dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension()
                            .map(|e| e == "pending")
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Finalize a pending session
    pub fn finalize_pending(&self, pending_path: &Path) -> Result<CompletedSession, StorageError> {
        // Read the pending file to get metadata
        let file = File::open(pending_path).map_err(|_| StorageError::FileNotFound)?;
        let mut decoder = crate::codec::Decoder::new(std::io::BufReader::new(file));
        let meta = decoder.read_meta().map_err(|_| StorageError::ReadFailed)?;

        // Determine final path
        let final_path = Path::new(&self.config.sessions_dir).join(format!("{}.trs", meta.id));

        // Remove .pending extension by renaming
        fs::rename(pending_path, &final_path).map_err(|_| StorageError::WriteFailed)?;

        Ok(CompletedSession {
            id: meta.id.clone(),
            data_path: final_path.to_string_lossy().to_string(),
            meta,
        })
    }

    /// Delete a session file
    pub fn delete_session(&self, path: &str) -> Result<(), StorageError> {
        fs::remove_file(path).map_err(|_| StorageError::FileNotFound)
    }

    /// Get export directory path
    pub fn export_dir(&self) -> &str {
        &self.config.export_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn temp_config() -> StorageConfig {
        let base = env::temp_dir().join(format!("trackrecord_test_{}", std::process::id()));
        StorageConfig {
            sessions_dir: base.join("sessions").to_string_lossy().to_string(),
            pending_dir: base.join("pending").to_string_lossy().to_string(),
            export_dir: base.join("exports").to_string_lossy().to_string(),
        }
    }

    #[test]
    fn test_session_writer_finish() {
        let config = temp_config();
        let mut writer =
            SessionWriter::new(&config, "test-001".to_string(), CaptureRate::Standard).unwrap();

        writer
            .write_sample(RawSample {
                seq: 0,
                sensor_ns: 0,
                system_ns: 0,
                ax: 0.0,
                ay: 0.0,
                az: 9.8,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            })
            .unwrap();

        let completed = writer.finish().unwrap();
        assert_eq!(completed.id, "test-001");
        assert!(Path::new(&completed.data_path).exists());

        // Cleanup
        let _ = fs::remove_dir_all(Path::new(&config.sessions_dir).parent().unwrap());
    }
}

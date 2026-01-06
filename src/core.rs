//! TrackRecordCore - Main API object that ties all subsystems together.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{bounded, Receiver, Sender};

use crate::codec::Decoder;
use crate::dejitter::{Dejitter, DejitterConfig};
use crate::detector::{Detector, DetectorConfig, StateEvent};
use crate::export::{self, format_extension, format_mime_type};
use crate::live::{LiveDataCallback, LivePublisher};
use crate::platform::{BackendFactory, PlatformBackendFactory, SensorBackend};
use crate::processing::{classify_segments, find_peaks};
use crate::storage::{SessionWriter, StorageManager};
use crate::types::*;

/// Channel capacity for sample pipeline
const SAMPLE_CHANNEL_CAPACITY: usize = 4096;

/// Builder for TrackRecordCore with IoC support
pub struct TrackRecordCoreBuilder {
    config: Config,
    storage_config: StorageConfig,
    backend_factory: Option<Arc<dyn BackendFactory>>,
}

impl TrackRecordCoreBuilder {
    pub fn new(config: Config, storage_config: StorageConfig) -> Self {
        Self {
            config,
            storage_config,
            backend_factory: None,
        }
    }

    /// Inject a custom backend factory (for testing)
    pub fn with_backend_factory<F: BackendFactory + 'static>(mut self, factory: F) -> Self {
        self.backend_factory = Some(Arc::new(factory));
        self
    }

    /// Build the TrackRecordCore
    pub fn build(self) -> Result<Arc<TrackRecordCore>, InitError> {
        let storage = StorageManager::new(self.storage_config)?;

        let backend_factory: Arc<dyn BackendFactory> = self
            .backend_factory
            .unwrap_or_else(|| Arc::new(PlatformBackendFactory));

        Ok(Arc::new(TrackRecordCore {
            config: self.config,
            storage,
            backend_factory,
            backend: Mutex::new(None),
            running: AtomicBool::new(false),
            current_state: RwLock::new(RideState::Idle),
            current_rate: RwLock::new(CaptureRate::Standard),
            processor_handle: Mutex::new(None),
            stop_signal: Mutex::new(None),
            live_publisher: Arc::new(LivePublisher::new()),
            sample_count: AtomicU64::new(0),
        }))
    }
}

/// Main library object exposed via UniFFI
#[derive(uniffi::Object)]
pub struct TrackRecordCore {
    config: Config,
    storage: StorageManager,

    // Backend factory (IoC)
    backend_factory: Arc<dyn BackendFactory>,

    // Sensor backend instance
    backend: Mutex<Option<Box<dyn SensorBackend>>>,

    // Pipeline state
    running: AtomicBool,
    current_state: RwLock<RideState>,
    current_rate: RwLock<CaptureRate>,

    // Processing thread
    processor_handle: Mutex<Option<JoinHandle<()>>>,
    stop_signal: Mutex<Option<Sender<()>>>,

    // Live data
    live_publisher: Arc<LivePublisher>,

    // Statistics
    sample_count: AtomicU64,
}

#[uniffi::export]
impl TrackRecordCore {
    /// Initialize the sensor library (uses platform default backend)
    #[uniffi::constructor]
    pub fn new(config: Config, storage_config: StorageConfig) -> Result<Arc<Self>, InitError> {
        TrackRecordCoreBuilder::new(config, storage_config).build()
    }

    /// Start sensor capture
    pub fn start(self: &Arc<Self>) -> Result<(), SensorError> {
        if self.running.load(Ordering::Acquire) {
            return Err(SensorError::AlreadyRunning);
        }

        let rate = self.config.capture_rate;

        // Create sample channel
        let (sample_tx, sample_rx) = bounded::<RawSample>(SAMPLE_CHANNEL_CAPACITY);
        let (stop_tx, stop_rx) = bounded::<()>(1);

        // Create backend using injected factory
        let mut backend = self.backend_factory.create(sample_tx)?;

        // Start sensor
        backend.start(rate)?;

        // Store backend
        *self.backend.lock().unwrap() = Some(backend);
        *self.stop_signal.lock().unwrap() = Some(stop_tx);

        // Start processing thread
        let core = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("trackrecord-processor".to_string())
            .spawn(move || {
                core.processing_loop(sample_rx, stop_rx);
            })
            .map_err(|_| SensorError::StartFailed)?;

        *self.processor_handle.lock().unwrap() = Some(handle);

        // Update state
        *self.current_rate.write().unwrap() = rate;
        *self.current_state.write().unwrap() = RideState::Detecting;
        self.running.store(true, Ordering::Release);
        self.sample_count.store(0, Ordering::Release);

        Ok(())
    }

    /// Stop all capture
    pub fn stop(&self) {
        if !self.running.load(Ordering::Acquire) {
            return;
        }

        // Signal stop
        if let Some(stop_tx) = self.stop_signal.lock().unwrap().take() {
            let _ = stop_tx.send(());
        }

        // Stop backend
        if let Some(backend) = self.backend.lock().unwrap().as_mut() {
            backend.stop();
        }

        // Wait for processor thread
        if let Some(handle) = self.processor_handle.lock().unwrap().take() {
            let _ = handle.join();
        }

        *self.current_state.write().unwrap() = RideState::Idle;
        self.running.store(false, Ordering::Release);
    }

    /// Force a specific capture rate
    pub fn force_rate(&self, rate: CaptureRate) -> Result<(), SensorError> {
        if let Some(backend) = self.backend.lock().unwrap().as_mut() {
            backend.set_rate(rate)?;
            *self.current_rate.write().unwrap() = rate;
        }
        Ok(())
    }

    /// Get current state
    pub fn state(&self) -> RideState {
        *self.current_state.read().unwrap()
    }

    /// Get current capture rate
    pub fn capture_rate(&self) -> CaptureRate {
        *self.current_rate.read().unwrap()
    }

    /// Get sensor capabilities
    pub fn capabilities(&self) -> Option<SensorCapabilities> {
        self.backend
            .lock()
            .unwrap()
            .as_ref()
            .map(|b| b.capabilities())
    }

    /// Get sample count since start
    pub fn sample_count(&self) -> u64 {
        self.sample_count.load(Ordering::Relaxed)
    }

    /// Check if running
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Subscribe to live data updates
    pub fn subscribe_live(&self, callback: Box<dyn LiveDataCallback>) -> u64 {
        self.live_publisher.subscribe(callback)
    }

    /// Unsubscribe from live data updates
    pub fn unsubscribe_live(&self, subscription_id: u64) {
        self.live_publisher.unsubscribe(subscription_id);
    }

    /// Read metadata from session file (fast, for list views)
    pub fn read_session_meta(&self, path: &str) -> Result<SessionMeta, CodecError> {
        let file = std::fs::File::open(path).map_err(|e| CodecError::Io(e.to_string()))?;
        let mut decoder = Decoder::new(std::io::BufReader::new(file));
        decoder.read_meta()
    }

    /// Compute full stats from session file
    pub fn read_session_stats(&self, path: &str) -> Result<SessionStats, CodecError> {
        let file = std::fs::File::open(path).map_err(|e| CodecError::Io(e.to_string()))?;
        let mut decoder = Decoder::new(std::io::BufReader::new(file));
        let (meta, samples) = decoder.read_samples()?;

        let start_ns = samples.first().map(|s| s.sensor_ns).unwrap_or(0);

        // Calculate detailed stats
        let mut max_vertical_g = 0.0f32;
        let mut max_lateral_g = 0.0f32;

        for sample in &samples {
            let vert = (sample.az / 9.80665).abs();
            let lat = ((sample.ax * sample.ax + sample.ay * sample.ay).sqrt() / 9.80665).abs();
            max_vertical_g = max_vertical_g.max(vert);
            max_lateral_g = max_lateral_g.max(lat);
        }

        let peak_moments = find_peaks(&samples, start_ns);
        let segments = classify_segments(&samples, start_ns);

        Ok(SessionStats {
            meta,
            max_vertical_g,
            max_lateral_g,
            peak_moments,
            segments,
        })
    }

    /// List pending sessions (crash recovery)
    pub fn list_pending_sessions(&self) -> Vec<String> {
        self.storage
            .list_pending()
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    }

    /// Finalize a pending session
    pub fn finalize_pending(&self, pending_path: &str) -> Result<CompletedSession, StorageError> {
        self.storage
            .finalize_pending(std::path::Path::new(pending_path))
    }

    /// Delete a session file
    pub fn delete_session(&self, path: &str) -> Result<(), StorageError> {
        self.storage.delete_session(path)
    }

    /// Export session to file
    pub fn export_session(
        &self,
        session_path: &str,
        options: ExportOptions,
    ) -> Result<ExportResult, ExportError> {
        export::export_session(session_path, self.storage.export_dir(), &options)
    }

    /// Get file extension for export format
    pub fn export_extension(&self, format: ExportFormat) -> String {
        format_extension(format).to_string()
    }

    /// Get MIME type for export format
    pub fn export_mime_type(&self, format: ExportFormat) -> String {
        format_mime_type(format).to_string()
    }

    /// Clean up export files older than given age
    pub fn cleanup_exports(&self, max_age_seconds: u64) -> u32 {
        let export_dir = self.storage.export_dir();
        let mut count = 0;

        if let Ok(entries) = std::fs::read_dir(export_dir) {
            let now = std::time::SystemTime::now();
            let max_age = std::time::Duration::from_secs(max_age_seconds);

            for entry in entries.flatten() {
                if let Ok(metadata) = entry.metadata() {
                    if let Ok(modified) = metadata.modified() {
                        if let Ok(age) = now.duration_since(modified) {
                            if age > max_age {
                                if std::fs::remove_file(entry.path()).is_ok() {
                                    count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        count
    }

    /// Verify iOS API surface (iOS only, no-op on other platforms)
    pub fn verify_api(&self) -> Result<(), ApiError> {
        Ok(())
    }
}

impl TrackRecordCore {
    /// Main processing loop - runs in dedicated thread
    fn processing_loop(self: &Arc<Self>, sample_rx: Receiver<RawSample>, stop_rx: Receiver<()>) {
        let interval_ns = (1_000_000_000.0 / self.config.capture_rate.nominal_hz()) as i64;

        let mut dejitter = Dejitter::new(DejitterConfig {
            expected_interval_ns: interval_ns,
            ..Default::default()
        });

        let mut detector = Detector::new(DetectorConfig {
            motion_threshold_g: self.config.motion_threshold_g,
            ride_confirm_ms: self.config.ride_confirm_ms,
            idle_timeout_ms: self.config.idle_timeout_ms,
            ..Default::default()
        });

        // Session writer (created when ride becomes active)
        let mut session_writer: Option<SessionWriter> = None;
        let mut session_id_counter = 0u64;

        loop {
            // Check for stop signal (non-blocking)
            if stop_rx.try_recv().is_ok() {
                break;
            }

            // Receive sample with timeout
            match sample_rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(raw_sample) => {
                    self.sample_count.fetch_add(1, Ordering::Relaxed);

                    // Dejitter
                    let processed = dejitter.process(raw_sample);

                    // Detect ride state
                    let event = detector.process(&processed);
                    let state = detector.state();

                    // Update current state
                    *self.current_state.write().unwrap() = state;

                    // Publish live data
                    self.live_publisher.publish_sample(&processed, state);

                    // Handle state transitions
                    match event {
                        StateEvent::Transition { from, to } => {
                            self.live_publisher.publish_state_change(from, to);

                            match to {
                                RideState::Active => {
                                    // Start recording
                                    session_id_counter += 1;
                                    let id = format!(
                                        "session_{}_{}",
                                        chrono_lite_timestamp(),
                                        session_id_counter
                                    );

                                    if let Ok(writer) =
                                        self.storage.create_session(id, self.config.capture_rate)
                                    {
                                        self.live_publisher.reset(processed.corrected_ns);
                                        session_writer = Some(writer);
                                    }
                                }
                                RideState::Idle => {
                                    // Abort incomplete session
                                    if let Some(writer) = session_writer.take() {
                                        writer.abort();
                                    }
                                }
                                _ => {}
                            }
                        }
                        StateEvent::RideComplete => {
                            // Finalize session
                            if let Some(writer) = session_writer.take() {
                                if let Ok(completed) = writer.finish() {
                                    self.live_publisher.publish_ride_complete(completed);
                                }
                            }
                            detector.reset();
                        }
                        StateEvent::None => {}
                    }

                    // Write sample to session if recording
                    if let Some(writer) = session_writer.as_mut() {
                        let _ = writer.write_sample(raw_sample);
                    }
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                    // No sample, continue loop
                }
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    // Channel closed, exit
                    break;
                }
            }
        }

        // Clean up any active session
        if let Some(writer) = session_writer.take() {
            let _ = writer.finish();
        }
    }
}

impl Drop for TrackRecordCore {
    fn drop(&mut self) {
        // Stop if running
        if self.running.load(Ordering::Acquire) {
            if let Some(stop_tx) = self.stop_signal.lock().unwrap().take() {
                let _ = stop_tx.send(());
            }
            if let Some(backend) = self.backend.lock().unwrap().as_mut() {
                backend.stop();
            }
            if let Some(handle) = self.processor_handle.lock().unwrap().take() {
                let _ = handle.join();
            }
        }
    }
}

/// Generate a simple timestamp string
fn chrono_lite_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", duration.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::mock::MockBackendFactory;
    use std::env;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn test_storage_config() -> StorageConfig {
        let base = env::temp_dir().join(format!(
            "trackrecord_core_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        StorageConfig {
            sessions_dir: base.join("sessions").to_string_lossy().to_string(),
            pending_dir: base.join("pending").to_string_lossy().to_string(),
            export_dir: base.join("exports").to_string_lossy().to_string(),
        }
    }

    #[test]
    fn test_core_creation_with_mock() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build();

        assert!(core.is_ok());
    }

    #[test]
    fn test_core_start_stop_with_mock() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        assert!(!core.is_running());
        assert_eq!(core.state(), RideState::Idle);

        core.start().unwrap();
        assert!(core.is_running());

        // Let it run briefly
        thread::sleep(Duration::from_millis(50));
        assert!(core.sample_count() > 0);

        core.stop();
        assert!(!core.is_running());
        assert_eq!(core.state(), RideState::Idle);
    }

    #[test]
    fn test_core_double_start_fails() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        core.start().unwrap();
        let result = core.start();
        assert!(matches!(result, Err(SensorError::AlreadyRunning)));

        core.stop();
    }

    #[test]
    fn test_live_subscription_with_mock() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        let sample_count = Arc::new(AtomicUsize::new(0));
        let sample_count_clone = Arc::clone(&sample_count);

        struct TestCallback {
            count: Arc<AtomicUsize>,
        }

        impl LiveDataCallback for TestCallback {
            fn on_sample(&self, _sample: LiveSample) {
                self.count.fetch_add(1, Ordering::Relaxed);
            }
            fn on_state_change(&self, _old: RideState, _new: RideState) {}
            fn on_ride_complete(&self, _session: CompletedSession) {}
        }

        let callback = Box::new(TestCallback {
            count: sample_count_clone,
        });
        let sub_id = core.subscribe_live(callback);

        core.start().unwrap();
        thread::sleep(Duration::from_millis(100));
        core.stop();

        core.unsubscribe_live(sub_id);

        assert!(
            sample_count.load(Ordering::Relaxed) > 0,
            "Should have received samples via callback"
        );
    }

    #[test]
    fn test_initial_state() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        assert_eq!(core.state(), RideState::Idle);
    }

    #[test]
    fn test_export_helpers() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        assert_eq!(core.export_extension(ExportFormat::Csv), "csv");
        assert_eq!(core.export_mime_type(ExportFormat::Json), "application/json");
    }

    #[test]
    fn test_capabilities_available_after_start() {
        let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        // Before start, no capabilities (no backend created yet)
        assert!(core.capabilities().is_none());

        core.start().unwrap();

        // After start, capabilities available
        let caps = core.capabilities();
        assert!(caps.is_some());
        assert!(caps.unwrap().has_gyro);

        core.stop();
    }
}

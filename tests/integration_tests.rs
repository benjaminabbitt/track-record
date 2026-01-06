//! Integration tests for the Track Record sensor library.
//!
//! These tests verify the full pipeline from sensor → dejitter → detector → storage → export
//! using mock backends to simulate various scenarios.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use trackrecord_sensor::core::TrackRecordCoreBuilder;
use trackrecord_sensor::live::LiveDataCallback;
use trackrecord_sensor::platform::mock::MockBackendFactory;
use trackrecord_sensor::platform::BackendFactory;
use trackrecord_sensor::types::*;

fn test_storage_config() -> StorageConfig {
    let base = std::env::temp_dir().join(format!(
        "trackrecord_integration_test_{}_{}",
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

// =============================================================================
// Pipeline Integration Tests
// =============================================================================

#[test]
fn test_pipeline_receives_samples_from_mock_backend() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    core.start().unwrap();
    thread::sleep(Duration::from_millis(200));

    let count = core.sample_count();
    core.stop();

    assert!(count > 0, "Pipeline should receive samples from mock backend");
    // At 200Hz default rate, we should get ~40 samples in 200ms
    assert!(count >= 10, "Expected at least 10 samples, got {}", count);
}

#[test]
fn test_pipeline_with_high_g_triggers_detection() {
    let config = Config {
        capture_rate: CaptureRate::Standard,
        motion_threshold_g: 0.3,
        ride_confirm_ms: 100, // Fast confirmation for testing
        idle_timeout_ms: 200,
        ..Default::default()
    };

    // Use constant high G to trigger motion detection
    let core = TrackRecordCoreBuilder::new(config, test_storage_config())
        .with_backend_factory(MockBackendFactory::constant_g(2.0))
        .build()
        .unwrap();

    core.start().unwrap();
    thread::sleep(Duration::from_millis(300));

    let state = core.state();
    core.stop();

    // Should have detected motion and moved past Idle
    assert_ne!(state, RideState::Idle, "High G should trigger motion detection");
}

#[test]
fn test_pipeline_stationary_stays_detecting() {
    let config = Config {
        capture_rate: CaptureRate::Standard,
        motion_threshold_g: 0.3,
        ..Default::default()
    };

    let core = TrackRecordCoreBuilder::new(config, test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    core.start().unwrap();
    thread::sleep(Duration::from_millis(100));

    // Stationary (1g) should not trigger motion beyond threshold
    // State could be Detecting or Idle depending on timing
    let state = core.state();
    core.stop();

    assert!(
        state == RideState::Idle || state == RideState::Detecting,
        "Stationary should stay in Idle or Detecting, got {:?}",
        state
    );
}

// =============================================================================
// Live Data Subscription Tests
// =============================================================================

struct TestCallback {
    sample_count: Arc<AtomicUsize>,
    state_changes: Arc<AtomicUsize>,
}

impl LiveDataCallback for TestCallback {
    fn on_sample(&self, _sample: LiveSample) {
        self.sample_count.fetch_add(1, Ordering::Relaxed);
    }

    fn on_state_change(&self, _old: RideState, _new: RideState) {
        self.state_changes.fetch_add(1, Ordering::Relaxed);
    }

    fn on_ride_complete(&self, _session: CompletedSession) {}
}

#[test]
fn test_live_subscription_receives_samples() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    let sample_count = Arc::new(AtomicUsize::new(0));
    let state_changes = Arc::new(AtomicUsize::new(0));

    let callback = Box::new(TestCallback {
        sample_count: Arc::clone(&sample_count),
        state_changes: Arc::clone(&state_changes),
    });

    let sub_id = core.subscribe_live(callback);

    core.start().unwrap();
    thread::sleep(Duration::from_millis(150));
    core.stop();

    core.unsubscribe_live(sub_id);

    let received = sample_count.load(Ordering::Relaxed);
    assert!(received > 0, "Should receive samples via subscription");
}

#[test]
fn test_multiple_subscribers() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    let count1 = Arc::new(AtomicUsize::new(0));
    let count2 = Arc::new(AtomicUsize::new(0));

    let callback1 = Box::new(TestCallback {
        sample_count: Arc::clone(&count1),
        state_changes: Arc::new(AtomicUsize::new(0)),
    });

    let callback2 = Box::new(TestCallback {
        sample_count: Arc::clone(&count2),
        state_changes: Arc::new(AtomicUsize::new(0)),
    });

    let sub1 = core.subscribe_live(callback1);
    let sub2 = core.subscribe_live(callback2);

    core.start().unwrap();
    thread::sleep(Duration::from_millis(100));
    core.stop();

    core.unsubscribe_live(sub1);
    core.unsubscribe_live(sub2);

    let c1 = count1.load(Ordering::Relaxed);
    let c2 = count2.load(Ordering::Relaxed);

    assert!(c1 > 0, "Subscriber 1 should receive samples");
    assert!(c2 > 0, "Subscriber 2 should receive samples");
    assert_eq!(c1, c2, "Both subscribers should receive same count");
}

#[test]
fn test_unsubscribe_stops_callbacks() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    let count = Arc::new(AtomicUsize::new(0));
    let callback = Box::new(TestCallback {
        sample_count: Arc::clone(&count),
        state_changes: Arc::new(AtomicUsize::new(0)),
    });

    let sub_id = core.subscribe_live(callback);

    core.start().unwrap();
    thread::sleep(Duration::from_millis(50));

    // Unsubscribe while running
    core.unsubscribe_live(sub_id);
    let count_at_unsub = count.load(Ordering::Relaxed);

    thread::sleep(Duration::from_millis(50));
    core.stop();

    let final_count = count.load(Ordering::Relaxed);

    // Count should not have increased much after unsubscribe
    // (allowing some margin for in-flight callbacks)
    assert!(
        final_count <= count_at_unsub + 5,
        "Count should stop after unsubscribe: {} vs {}",
        final_count,
        count_at_unsub
    );
}

// =============================================================================
// Codec Round-trip Tests
// =============================================================================

#[test]
fn test_codec_roundtrip_with_real_samples() {
    use std::io::Cursor;
    use trackrecord_sensor::codec::{Decoder, Encoder};

    let samples: Vec<RawSample> = (0..100)
        .map(|i| RawSample {
            seq: i,
            sensor_ns: i as i64 * 5_000_000, // 5ms intervals
            system_ns: i as i64 * 5_000_000,
            ax: 0.1 * (i as f32),
            ay: -0.05 * (i as f32),
            az: 9.8 + 0.5 * ((i as f32) * 0.1).sin(),
            gx: 0.01,
            gy: -0.02,
            gz: 0.005,
        })
        .collect();

    // Encode
    let mut buffer = Vec::new();
    let mut encoder = Encoder::new(&mut buffer, "test-roundtrip".to_string(), CaptureRate::Standard);
    for sample in &samples {
        encoder.push_sample(*sample);
    }
    let meta = encoder.finish().unwrap();

    assert_eq!(meta.sample_count, 100);
    assert_eq!(meta.id, "test-roundtrip");

    // Decode
    let mut decoder = Decoder::new(Cursor::new(&buffer));
    let (decoded_meta, decoded_samples) = decoder.read_samples().unwrap();

    assert_eq!(decoded_meta.sample_count, 100);
    assert_eq!(decoded_samples.len(), 100);

    // Verify samples match
    for (orig, decoded) in samples.iter().zip(decoded_samples.iter()) {
        assert_eq!(orig.seq, decoded.seq);
        assert!((orig.ax - decoded.ax).abs() < 0.0001);
        assert!((orig.ay - decoded.ay).abs() < 0.0001);
        assert!((orig.az - decoded.az).abs() < 0.0001);
    }
}

#[test]
fn test_codec_handles_empty_session() {
    use std::io::Cursor;
    use trackrecord_sensor::codec::{Decoder, Encoder};

    let mut buffer = Vec::new();
    let encoder = Encoder::new(&mut buffer, "empty-session".to_string(), CaptureRate::Low);
    let meta = encoder.finish().unwrap();

    assert_eq!(meta.sample_count, 0);

    let mut decoder = Decoder::new(Cursor::new(&buffer));
    let (decoded_meta, decoded_samples) = decoder.read_samples().unwrap();

    assert_eq!(decoded_meta.sample_count, 0);
    assert_eq!(decoded_samples.len(), 0);
}

// =============================================================================
// Ingest Buffer Stress Tests
// =============================================================================

#[test]
fn test_ingest_buffer_high_throughput() {
    use trackrecord_sensor::ingest::IngestBuffer;

    let mut buffer = IngestBuffer::new();

    // Push many samples rapidly
    for i in 0..5000 {
        let sample = RawSample {
            seq: i,
            sensor_ns: i as i64 * 1000,
            system_ns: i as i64 * 1000,
            ax: 0.0,
            ay: 0.0,
            az: 9.8,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        };
        buffer.push(sample);
    }

    // Pop all and verify order
    let mut last_seq = 0;
    let mut pop_count = 0;
    while let Some(sample) = buffer.pop() {
        if pop_count > 0 {
            assert!(sample.seq > last_seq, "Samples should be in order");
        }
        last_seq = sample.seq;
        pop_count += 1;
    }

    assert!(pop_count > 0, "Should have popped samples");
}

#[test]
fn test_ingest_buffer_concurrent_access() {
    use std::sync::Mutex;
    use trackrecord_sensor::ingest::IngestBuffer;

    let buffer = Arc::new(Mutex::new(IngestBuffer::new()));

    // Producer thread
    let buffer_producer = Arc::clone(&buffer);
    let producer = thread::spawn(move || {
        for i in 0..1000 {
            let sample = RawSample {
                seq: i,
                sensor_ns: i as i64,
                system_ns: i as i64,
                ax: 0.0,
                ay: 0.0,
                az: 9.8,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            };
            buffer_producer.lock().unwrap().push(sample);
            if i % 100 == 0 {
                thread::yield_now();
            }
        }
    });

    // Consumer thread
    let buffer_consumer = Arc::clone(&buffer);
    let consumer = thread::spawn(move || {
        let mut count = 0;
        for _ in 0..2000 {
            if buffer_consumer.lock().unwrap().pop().is_some() {
                count += 1;
            }
            thread::yield_now();
        }
        count
    });

    producer.join().unwrap();
    let consumed = consumer.join().unwrap();

    // Drain remaining
    let remaining = {
        let mut buf = buffer.lock().unwrap();
        let mut count = 0;
        while buf.pop().is_some() {
            count += 1;
        }
        count
    };

    assert_eq!(
        consumed + remaining,
        1000,
        "All samples should be accounted for"
    );
}

// =============================================================================
// Dejitter Tests
// =============================================================================

#[test]
fn test_dejitter_corrects_jittery_timestamps() {
    use trackrecord_sensor::dejitter::{Dejitter, DejitterConfig};

    let mut dejitter = Dejitter::new(DejitterConfig {
        expected_interval_ns: 5_000_000, // 5ms = 200Hz
        max_jitter_ns: 1_000_000,
        gap_threshold_mult: 2.0,
    });

    // Create samples with jitter
    let jittery_timestamps = [
        0,
        5_100_000,  // +100us jitter
        9_800_000,  // -200us jitter
        15_200_000, // +200us jitter
        19_900_000, // -100us jitter
    ];

    let mut corrected = Vec::new();
    for (i, &ts) in jittery_timestamps.iter().enumerate() {
        let sample = RawSample {
            seq: i as u64,
            sensor_ns: ts,
            system_ns: ts,
            ax: 0.0,
            ay: 0.0,
            az: 9.8,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        };
        let processed = dejitter.process(sample);
        corrected.push(processed.corrected_ns);
    }

    // Corrected timestamps should be more regular
    for i in 1..corrected.len() {
        let interval = corrected[i] - corrected[i - 1];
        // Should be closer to 5ms than the original jittery intervals
        assert!(
            (interval - 5_000_000).abs() < 500_000,
            "Corrected interval {} should be close to 5ms",
            interval
        );
    }
}

// =============================================================================
// Detector State Machine Tests
// =============================================================================

#[test]
fn test_detector_state_transitions() {
    use trackrecord_sensor::dejitter::ProcessedSample;
    use trackrecord_sensor::detector::{Detector, DetectorConfig, StateEvent};

    let mut detector = Detector::new(DetectorConfig {
        motion_threshold_g: 0.3,
        ride_confirm_ms: 100,
        idle_timeout_ms: 100,
        ..Default::default()
    });

    const G: f32 = 9.80665;

    // Helper to create processed sample
    let make_sample = |timestamp_ns: i64, g_value: f32| ProcessedSample {
        raw: RawSample {
            seq: 0,
            sensor_ns: timestamp_ns,
            system_ns: timestamp_ns,
            ax: 0.0,
            ay: 0.0,
            az: g_value * G,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        },
        corrected_ns: timestamp_ns,
        jitter_ns: 0,
        gap_detected: false,
    };

    // Start idle
    assert_eq!(detector.state(), RideState::Idle);

    // High G should trigger detecting
    let event = detector.process(&make_sample(0, 2.0));
    assert!(matches!(
        event,
        StateEvent::Transition {
            from: RideState::Idle,
            to: RideState::Detecting
        }
    ));
    assert_eq!(detector.state(), RideState::Detecting);

    // Continue high G to confirm ride
    for i in 1..50 {
        detector.process(&make_sample(i * 5_000_000, 2.0)); // 5ms intervals
    }

    // After enough time with motion, should be Active
    assert_eq!(detector.state(), RideState::Active);
}

// =============================================================================
// Export Format Tests
// =============================================================================

#[test]
fn test_export_csv_format() {
    use trackrecord_sensor::codec::Encoder;
    use trackrecord_sensor::export;

    // Create a session file
    let storage = test_storage_config();
    std::fs::create_dir_all(&storage.sessions_dir).unwrap();
    std::fs::create_dir_all(&storage.export_dir).unwrap();

    let session_path = format!("{}/test-export.trs", storage.sessions_dir);

    // Write session
    {
        let file = std::fs::File::create(&session_path).unwrap();
        let mut encoder = Encoder::new(file, "test-export".to_string(), CaptureRate::Standard);

        for i in 0..10 {
            encoder.push_sample(RawSample {
                seq: i,
                sensor_ns: i as i64 * 5_000_000,
                system_ns: i as i64 * 5_000_000,
                ax: 0.1,
                ay: 0.2,
                az: 9.8,
                gx: 0.01,
                gy: 0.02,
                gz: 0.03,
            });
        }
        encoder.finish().unwrap();
    }

    // Export to CSV
    let options = ExportOptions {
        format: ExportFormat::Csv,
        include_raw_timestamps: false,
        coordinate_frame: CoordinateFrame::Device,
        location: None,
    };

    let result = export::export_session(&session_path, &storage.export_dir, &options).unwrap();

    assert!(result.path.ends_with(".csv"));
    assert_eq!(result.mime_type, "text/csv");
    assert!(result.size > 0);

    // Verify CSV content
    let content = std::fs::read_to_string(&result.path).unwrap();
    assert!(content.contains("time_s"));
    assert!(content.contains("ax"));
    assert!(content.contains("g_total"));

    // Cleanup
    let _ = std::fs::remove_dir_all(std::path::Path::new(&storage.sessions_dir).parent().unwrap());
}

#[test]
fn test_export_json_format() {
    use trackrecord_sensor::codec::Encoder;
    use trackrecord_sensor::export;

    let storage = test_storage_config();
    std::fs::create_dir_all(&storage.sessions_dir).unwrap();
    std::fs::create_dir_all(&storage.export_dir).unwrap();

    let session_path = format!("{}/test-json.trs", storage.sessions_dir);

    {
        let file = std::fs::File::create(&session_path).unwrap();
        let mut encoder = Encoder::new(file, "test-json".to_string(), CaptureRate::Standard);

        for i in 0..5 {
            encoder.push_sample(RawSample {
                seq: i,
                sensor_ns: i as i64 * 5_000_000,
                system_ns: i as i64 * 5_000_000,
                ax: 0.0,
                ay: 0.0,
                az: 9.8,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            });
        }
        encoder.finish().unwrap();
    }

    let options = ExportOptions {
        format: ExportFormat::Json,
        include_raw_timestamps: false,
        coordinate_frame: CoordinateFrame::Device,
        location: None,
    };

    let result = export::export_session(&session_path, &storage.export_dir, &options).unwrap();

    assert!(result.path.ends_with(".json"));
    assert_eq!(result.mime_type, "application/json");

    let content = std::fs::read_to_string(&result.path).unwrap();
    assert!(content.contains("\"samples\""));
    assert!(content.contains("\"t\""));
    assert!(content.contains("\"g\""));

    let _ = std::fs::remove_dir_all(std::path::Path::new(&storage.sessions_dir).parent().unwrap());
}

// =============================================================================
// Mock Backend Pattern Tests
// =============================================================================

#[test]
fn test_mock_backend_sine_wave_pattern() {
    use crossbeam_channel::bounded;

    let (tx, rx) = bounded(500);
    let factory = MockBackendFactory::sine(1.5, 2.0); // 1.5g amplitude, 2Hz
    let mut backend = factory.create(tx).unwrap();

    backend.start(CaptureRate::Standard).unwrap();
    thread::sleep(Duration::from_millis(600)); // More than one period at 2Hz
    backend.stop();

    let samples: Vec<_> = rx.try_iter().collect();
    assert!(samples.len() >= 50, "Should have many samples, got {}", samples.len());

    // Verify we see varying G values (sine wave)
    let g_values: Vec<f32> = samples.iter()
        .map(|s| (s.ax.powi(2) + s.ay.powi(2) + s.az.powi(2)).sqrt() / 9.80665)
        .collect();

    let min_g = g_values.iter().cloned().fold(f32::INFINITY, f32::min);
    let max_g = g_values.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

    // With 1.5g amplitude around 1g base, should see range roughly 0.5g to 2.5g
    assert!(max_g - min_g > 1.0, "Should see G variation in sine wave: min={}, max={}", min_g, max_g);
}

#[test]
fn test_mock_backend_roller_coaster_pattern() {
    use crossbeam_channel::bounded;

    let (tx, rx) = bounded(2000);
    // Short ride for testing: 50ms idle, 200ms ride, 50ms idle = 300ms total
    let factory = MockBackendFactory::roller_coaster(50, 200, 50);
    let mut backend = factory.create(tx).unwrap();

    backend.start(CaptureRate::Maximum).unwrap();
    thread::sleep(Duration::from_millis(350)); // Slightly more than one cycle
    backend.stop();

    let samples: Vec<_> = rx.try_iter().collect();
    assert!(samples.len() >= 100, "Should have many samples at high rate");

    // Verify we see the lift hill → drop → loop pattern
    let mut saw_low_g = false;
    let mut saw_high_g = false;

    for sample in &samples {
        let g = (sample.ax.powi(2) + sample.ay.powi(2) + sample.az.powi(2)).sqrt() / 9.80665;
        if g < 0.5 {
            saw_low_g = true; // Drop phase
        }
        if g > 2.0 {
            saw_high_g = true; // Loop phase
        }
    }

    assert!(saw_low_g, "Should see low G (drop) during roller coaster");
    assert!(saw_high_g, "Should see high G (loop) during roller coaster");
}

#[test]
fn test_mock_backend_custom_samples() {
    use trackrecord_sensor::platform::mock::{MockConfig, MockPattern, MockSensorBackend};
    use crossbeam_channel::bounded;
    use trackrecord_sensor::platform::SensorBackend;

    let custom_samples = vec![
        RawSample {
            seq: 0, sensor_ns: 0, system_ns: 0,
            ax: 1.0, ay: 2.0, az: 3.0,
            gx: 0.1, gy: 0.2, gz: 0.3,
        },
        RawSample {
            seq: 1, sensor_ns: 0, system_ns: 0,
            ax: 4.0, ay: 5.0, az: 6.0,
            gx: 0.4, gy: 0.5, gz: 0.6,
        },
    ];

    let config = MockConfig {
        pattern: MockPattern::Custom { samples: custom_samples },
        ..Default::default()
    };

    let (tx, rx) = bounded(100);
    let mut backend = MockSensorBackend::new(config, tx);

    backend.start(CaptureRate::Low).unwrap();
    thread::sleep(Duration::from_millis(100));
    backend.stop();

    let samples: Vec<_> = rx.try_iter().collect();
    assert!(!samples.is_empty());

    // Verify samples alternate between the two custom patterns
    for sample in &samples {
        let is_first = (sample.ax - 1.0).abs() < 0.01;
        let is_second = (sample.ax - 4.0).abs() < 0.01;
        assert!(is_first || is_second, "Sample should match custom pattern");
    }
}

#[test]
fn test_mock_backend_generator_pattern() {
    use trackrecord_sensor::platform::mock::{MockConfig, MockPattern, MockSensorBackend};
    use crossbeam_channel::bounded;
    use trackrecord_sensor::platform::SensorBackend;
    use std::sync::Arc;

    let config = MockConfig {
        pattern: MockPattern::Generator(Arc::new(|seq, timestamp_ns| {
            RawSample {
                seq,
                sensor_ns: timestamp_ns,
                system_ns: timestamp_ns,
                ax: seq as f32,  // Unique per sample
                ay: 0.0,
                az: 9.8,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            }
        })),
        ..Default::default()
    };

    let (tx, rx) = bounded(100);
    let mut backend = MockSensorBackend::new(config, tx);

    backend.start(CaptureRate::Low).unwrap();
    thread::sleep(Duration::from_millis(100));
    backend.stop();

    let samples: Vec<_> = rx.try_iter().collect();
    assert!(!samples.is_empty());

    // Verify generator produces unique values
    for sample in &samples {
        assert_eq!(sample.ax, sample.seq as f32, "Generator should set ax to seq");
    }
}

// =============================================================================
// Rate Change Tests
// =============================================================================

#[test]
fn test_force_rate_while_running() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    core.start().unwrap();
    assert_eq!(core.capture_rate(), CaptureRate::Standard);

    core.force_rate(CaptureRate::Maximum).unwrap();
    assert_eq!(core.capture_rate(), CaptureRate::Maximum);

    core.force_rate(CaptureRate::Low).unwrap();
    assert_eq!(core.capture_rate(), CaptureRate::Low);

    core.stop();
}

#[test]
fn test_different_capture_rates() {
    for rate in [CaptureRate::Low, CaptureRate::Standard, CaptureRate::Maximum] {
        let config = Config {
            capture_rate: rate,
            ..Default::default()
        };

        let core = TrackRecordCoreBuilder::new(config, test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap();

        core.start().unwrap();
        assert_eq!(core.capture_rate(), rate);
        thread::sleep(Duration::from_millis(50));

        let count = core.sample_count();
        core.stop();

        assert!(count > 0, "Should receive samples at {:?} rate", rate);
    }
}

// =============================================================================
// Error Condition Tests
// =============================================================================

#[test]
fn test_double_start_returns_error() {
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
fn test_stop_when_not_running_is_noop() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    // Should not panic
    core.stop();
    core.stop();
    core.stop();

    assert!(!core.is_running());
}

#[test]
fn test_capabilities_none_before_start() {
    let core = TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    assert!(core.capabilities().is_none());

    core.start().unwrap();
    assert!(core.capabilities().is_some());

    core.stop();
}

// =============================================================================
// State Transition Tests
// =============================================================================

#[test]
fn test_state_change_callback_fires() {
    let config = Config {
        capture_rate: CaptureRate::Standard,
        motion_threshold_g: 0.3,
        ride_confirm_ms: 50,
        ..Default::default()
    };

    let core = TrackRecordCoreBuilder::new(config, test_storage_config())
        .with_backend_factory(MockBackendFactory::constant_g(2.5)) // High G to trigger detection
        .build()
        .unwrap();

    let state_changes = Arc::new(AtomicUsize::new(0));
    let state_changes_clone = Arc::clone(&state_changes);

    let callback = Box::new(TestCallback {
        sample_count: Arc::new(AtomicUsize::new(0)),
        state_changes: state_changes_clone,
    });

    core.subscribe_live(callback);
    core.start().unwrap();
    thread::sleep(Duration::from_millis(200));
    core.stop();

    let changes = state_changes.load(Ordering::Relaxed);
    assert!(changes >= 1, "Should have state changes, got {}", changes);
}

#[test]
fn test_detector_reset_returns_to_idle() {
    use trackrecord_sensor::dejitter::ProcessedSample;
    use trackrecord_sensor::detector::{Detector, DetectorConfig};

    let mut detector = Detector::new(DetectorConfig {
        motion_threshold_g: 0.3,
        ride_confirm_ms: 50,
        idle_timeout_ms: 100,
        ..Default::default()
    });

    const G: f32 = 9.80665;

    let make_sample = |timestamp_ns: i64, g_value: f32| ProcessedSample {
        raw: RawSample {
            seq: 0,
            sensor_ns: timestamp_ns,
            system_ns: timestamp_ns,
            ax: 0.0,
            ay: 0.0,
            az: g_value * G,
            gx: f32::NAN,
            gy: f32::NAN,
            gz: f32::NAN,
        },
        corrected_ns: timestamp_ns,
        jitter_ns: 0,
        gap_detected: false,
    };

    // Trigger motion
    detector.process(&make_sample(0, 2.0));
    for i in 1..30 {
        detector.process(&make_sample(i * 5_000_000, 2.0));
    }

    assert_ne!(detector.state(), RideState::Idle);

    // Reset should return to Idle
    detector.reset();
    assert_eq!(detector.state(), RideState::Idle);
}

// =============================================================================
// Processing Module Tests
// =============================================================================

#[test]
fn test_find_peaks_on_high_g_samples() {
    use trackrecord_sensor::processing::find_peaks;

    let samples: Vec<RawSample> = (0..100)
        .map(|i| {
            let g = if (40..60).contains(&i) { 3.0 } else { 1.0 };
            RawSample {
                seq: i as u64,
                sensor_ns: i as i64 * 10_000_000, // 10ms intervals
                system_ns: i as i64 * 10_000_000,
                ax: 0.0,
                ay: 0.0,
                az: g * 9.80665,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            }
        })
        .collect();

    let start_ns = samples[0].sensor_ns;
    let peaks = find_peaks(&samples, start_ns);

    assert!(!peaks.is_empty(), "Should find peaks in high G region");

    // Peak should be in the middle (40-60 range = 0.4-0.6s)
    for peak in &peaks {
        assert!(peak.time_s >= 0.4 && peak.time_s <= 0.6,
            "Peak at {} should be in high-G region", peak.time_s);
        assert!(peak.g_value > 2.5, "Peak g_value {} should be high", peak.g_value);
    }
}

#[test]
fn test_classify_segments() {
    use trackrecord_sensor::processing::classify_segments;

    let samples: Vec<RawSample> = (0..200)
        .map(|i| {
            // Create distinct segments:
            // 0-50: normal (1g)
            // 50-100: high G (3g) - peak/airtime
            // 100-150: low G (0.3g) - drop
            // 150-200: normal
            let g = if (50..100).contains(&i) { 3.0 }
                   else if (100..150).contains(&i) { 0.3 }
                   else { 1.0 };
            RawSample {
                seq: i as u64,
                sensor_ns: i as i64 * 10_000_000,
                system_ns: i as i64 * 10_000_000,
                ax: 0.0,
                ay: 0.0,
                az: g * 9.80665,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            }
        })
        .collect();

    let start_ns = samples[0].sensor_ns;
    let segments = classify_segments(&samples, start_ns);

    // Should find some classified segments
    assert!(!segments.is_empty(), "Should find segments in varied G data");
}

// =============================================================================
// Dejitter Edge Cases
// =============================================================================

#[test]
fn test_dejitter_handles_gap() {
    use trackrecord_sensor::dejitter::{Dejitter, DejitterConfig};

    let mut dejitter = Dejitter::new(DejitterConfig {
        expected_interval_ns: 5_000_000, // 5ms
        max_jitter_ns: 1_000_000,
        gap_threshold_mult: 2.0,
    });

    // Normal sample
    let s1 = dejitter.process(RawSample {
        seq: 0, sensor_ns: 0, system_ns: 0,
        ax: 0.0, ay: 0.0, az: 9.8,
        gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
    });

    // Second normal sample
    let s2 = dejitter.process(RawSample {
        seq: 1, sensor_ns: 5_000_000, system_ns: 5_000_000,
        ax: 0.0, ay: 0.0, az: 9.8,
        gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
    });

    // Gap - sample arrives 50ms late (10x expected interval)
    let s3 = dejitter.process(RawSample {
        seq: 2, sensor_ns: 55_000_000, system_ns: 55_000_000,
        ax: 0.0, ay: 0.0, az: 9.8,
        gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
    });

    assert!(!s1.gap_detected);
    assert!(!s2.gap_detected);
    assert!(s3.gap_detected, "Should detect gap after long delay");
}

#[test]
fn test_dejitter_first_sample() {
    use trackrecord_sensor::dejitter::{Dejitter, DejitterConfig};

    let mut dejitter = Dejitter::new(DejitterConfig::default());

    let sample = dejitter.process(RawSample {
        seq: 0, sensor_ns: 1000, system_ns: 1000,
        ax: 0.0, ay: 0.0, az: 9.8,
        gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
    });

    // First sample: corrected should equal raw
    assert_eq!(sample.corrected_ns, 1000);
    assert_eq!(sample.jitter_ns, 0);
    assert!(!sample.gap_detected);
}

// =============================================================================
// Concurrent Access Tests
// =============================================================================

#[test]
fn test_concurrent_start_stop() {
    let core = Arc::new(
        TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap()
    );

    let handles: Vec<_> = (0..5).map(|_| {
        let core = Arc::clone(&core);
        thread::spawn(move || {
            for _ in 0..10 {
                let _ = core.start();
                thread::sleep(Duration::from_millis(10));
                core.stop();
            }
        })
    }).collect();

    for handle in handles {
        handle.join().unwrap();
    }

    // Should end in a valid state
    assert!(!core.is_running());
}

#[test]
fn test_concurrent_subscribe_unsubscribe() {
    let core = Arc::new(
        TrackRecordCoreBuilder::new(Config::default(), test_storage_config())
            .with_backend_factory(MockBackendFactory::stationary())
            .build()
            .unwrap()
    );

    core.start().unwrap();

    let handles: Vec<_> = (0..10).map(|_| {
        let core = Arc::clone(&core);
        thread::spawn(move || {
            for _ in 0..20 {
                let callback = Box::new(TestCallback {
                    sample_count: Arc::new(AtomicUsize::new(0)),
                    state_changes: Arc::new(AtomicUsize::new(0)),
                });
                let id = core.subscribe_live(callback);
                thread::yield_now();
                core.unsubscribe_live(id);
            }
        })
    }).collect();

    for handle in handles {
        handle.join().unwrap();
    }

    core.stop();
}

// =============================================================================
// Storage and Session Tests
// =============================================================================

#[test]
fn test_session_file_created_on_ride() {
    use trackrecord_sensor::storage::StorageManager;

    let storage_config = test_storage_config();
    let storage = StorageManager::new(storage_config.clone()).unwrap();

    // Create a session
    let mut writer = storage.create_session("test-session".to_string(), CaptureRate::Standard).unwrap();

    // Write some samples
    for i in 0..10 {
        writer.write_sample(RawSample {
            seq: i, sensor_ns: i as i64 * 5_000_000, system_ns: i as i64 * 5_000_000,
            ax: 0.0, ay: 0.0, az: 9.8,
            gx: f32::NAN, gy: f32::NAN, gz: f32::NAN,
        }).unwrap();
    }

    // Finish session
    let completed = writer.finish().unwrap();

    assert!(!completed.data_path.is_empty());
    assert!(std::path::Path::new(&completed.data_path).exists());

    // Cleanup
    let _ = std::fs::remove_dir_all(std::path::Path::new(&storage_config.sessions_dir).parent().unwrap());
}

#[test]
fn test_list_pending_sessions() {
    let storage_config = test_storage_config();
    std::fs::create_dir_all(&storage_config.pending_dir).unwrap();

    // Create some pending files (must have .pending extension)
    for i in 0..3 {
        let path = format!("{}/pending_{}.pending", storage_config.pending_dir, i);
        std::fs::write(&path, b"dummy").unwrap();
    }

    let core = TrackRecordCoreBuilder::new(Config::default(), storage_config.clone())
        .with_backend_factory(MockBackendFactory::stationary())
        .build()
        .unwrap();

    let pending = core.list_pending_sessions();
    assert_eq!(pending.len(), 3);

    // Cleanup
    let _ = std::fs::remove_dir_all(std::path::Path::new(&storage_config.sessions_dir).parent().unwrap());
}

// =============================================================================
// Codec Edge Cases
// =============================================================================

#[test]
fn test_codec_large_sample_count() {
    use std::io::Cursor;
    use trackrecord_sensor::codec::{Decoder, Encoder};

    let sample_count: u64 = 10000;
    let samples: Vec<RawSample> = (0..sample_count)
        .map(|i| RawSample {
            seq: i,
            sensor_ns: i as i64 * 2_500_000, // 2.5ms intervals (400Hz)
            system_ns: i as i64 * 2_500_000,
            ax: (i as f32 * 0.01).sin(),
            ay: (i as f32 * 0.01).cos(),
            az: 9.8,
            gx: 0.001,
            gy: -0.002,
            gz: 0.0005,
        })
        .collect();

    let mut buffer = Vec::new();
    let mut encoder = Encoder::new(&mut buffer, "large-session".to_string(), CaptureRate::Maximum);
    for sample in &samples {
        encoder.push_sample(*sample);
    }
    let meta = encoder.finish().unwrap();

    assert_eq!(meta.sample_count, sample_count);

    let mut decoder = Decoder::new(Cursor::new(&buffer));
    let (decoded_meta, decoded_samples) = decoder.read_samples().unwrap();

    assert_eq!(decoded_meta.sample_count, sample_count);
    assert_eq!(decoded_samples.len(), sample_count as usize);
}

#[test]
fn test_codec_extreme_values() {
    use std::io::Cursor;
    use trackrecord_sensor::codec::{Decoder, Encoder};

    let samples = vec![
        RawSample {
            seq: 0, sensor_ns: 0, system_ns: 0,
            ax: f32::MAX / 2.0, ay: f32::MIN / 2.0, az: 0.0,
            gx: f32::MAX / 2.0, gy: f32::MIN / 2.0, gz: 0.0,
        },
        RawSample {
            seq: 1, sensor_ns: 1000, system_ns: 1000,
            ax: -0.0, ay: 0.0, az: f32::EPSILON,
            gx: -0.0, gy: 0.0, gz: f32::EPSILON,
        },
    ];

    let mut buffer = Vec::new();
    let mut encoder = Encoder::new(&mut buffer, "extreme".to_string(), CaptureRate::Standard);
    for sample in &samples {
        encoder.push_sample(*sample);
    }
    encoder.finish().unwrap();

    let mut decoder = Decoder::new(Cursor::new(&buffer));
    let (_, decoded) = decoder.read_samples().unwrap();

    assert_eq!(decoded.len(), 2);
}

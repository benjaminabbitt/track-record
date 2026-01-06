# Track Record Sensor Library Specification

**Version:** 0.6.0-draft  
**Date:** 2024-12-11  
**Status:** Draft  
**Target:** Android-primary, iOS 15+ extension

---

## 1. Overview

### 1.1 Purpose

A Rust library for high-frequency inertial sensor capture on mobile devices. Designed for roller coaster force logging where:

- Device is inaccessible during capture (pocket/secured mount)
- Automatic ride boundary detection required
- No user interaction possible during active ride
- Data integrity is paramount; processing latency is acceptable

### 1.2 Architecture Summary

```mermaid
flowchart TB
    subgraph platform["Platform App (Kotlin/Swift)"]
        direction TB
        subgraph ui["UI Layer"]
            live["Live UI Display"]
            sessions["Session Browser"]
            exportui["Export UI"]
        end
        subgraph data["Platform Data Layer"]
            storage["Session Storage<br/>(Room / Core Data)"]
            cloud["Cloud Sync<br/>(Firebase / CloudKit)"]
            files["File Provider"]
            auth["Auth & Keychain"]
        end
        subgraph services["Platform Services"]
            perms["Permissions"]
            foreground["Foreground Service"]
            background["Background Tasks"]
        end
    end

    platform <-->|"UniFFI"| rust

    subgraph rust["Rust Core Library"]
        direction TB
        subgraph sensors["Platform Sensor Abstraction"]
            android["Android NDK"]
            ios["iOS objc"]
        end
        
        sensors --> ingest["Ingest Buffer"]
        ingest --> dejitter["Dejitter"]
        dejitter --> detector["Ride Detector"]
        
        subgraph outputs["Outputs"]
            livepub["Live Publisher"]
            codec["Session Codec"]
            export["Export Encoder"]
        end
        
        detector --> livepub
        detector --> codec
        codec --> export
    end

    storage <-->|"bytes"| codec
    files <-->|"bytes"| export
    livepub -->|"LiveSample"| live
```

### 1.3 Responsibility Boundary

| Component | Rust Core | Platform Layer |
|-----------|-----------|----------------|
| **Sensor access** | ✓ NDK/objc | Permissions only |
| **Sample processing** | ✓ Dejitter, filter | — |
| **Ride detection** | ✓ State machine | — |
| **Session encoding** | ✓ Binary codec | — |
| **Export formats** | ✓ Generate bytes | Save/share files |
| **Session storage** | — | ✓ Room/Core Data |
| **Cloud sync** | — | ✓ Firebase/CloudKit |
| **Auth** | — | ✓ Platform identity |
| **Background scheduling** | — | ✓ WorkManager/BGTask |
| **Live UI** | Publish data | ✓ Render |

### 1.4 Design Constraints

| Constraint | Rationale |
|------------|-----------|
| No user prompts during capture | Phone secured/inaccessible on ride |
| Sub-10ms ingest latency | Prevent sample loss at 800Hz |
| Graceful degradation | Must function without gyro, direct channels |
| Deterministic memory | Pre-allocated buffers, no runtime allocation in hot path |
| Rust-native sensor access | Eliminates FFI overhead on hot path |
| Platform-native storage | Leverage iCloud/Google backup, migrations, encryption |

### 1.5 Crate Structure

```
trackrecord-sensor/
├── Cargo.toml
├── src/
│   ├── lib.rs              # Public API, UniFFI exports
│   ├── platform/
│   │   ├── mod.rs          # Platform sensor trait
│   │   ├── android/
│   │   │   ├── mod.rs
│   │   │   ├── sensor.rs   # ASensorManager, ASensorEventQueue
│   │   │   ├── direct.rs   # Direct channel / AHardwareBuffer
│   │   │   └── jni.rs      # JNI exports
│   │   └── ios/
│   │       ├── mod.rs
│   │       ├── version.rs      # iOS version detection
│   │       └── coremotion.rs   # Uses objc2-core-motion crate
│   ├── ingest.rs           # Ring buffer, sample intake
│   ├── dejitter.rs         # Timestamp correction
│   ├── detector.rs         # Ride state machine
│   ├── processing.rs       # Signal analysis
│   ├── storage.rs          # File-based session writer
│   ├── codec.rs            # .trs file format encode/decode
│   ├── export.rs           # GPX, CSV, JSON format generators
│   ├── live.rs             # Real-time data subscription
│   └── types.rs            # Shared data structures
├── uniffi/
│   └── trackrecord.udl
└── tests/
    └── ...
```

---

## 2. iOS Binding Strategy

### 2.1 Using `objc2` Ecosystem

Rather than maintaining a custom binding generator, we use the `objc2` crate ecosystem which provides pre-generated, type-safe bindings for Apple frameworks.

```toml
# Cargo.toml

[target.'cfg(target_os = "ios")'.dependencies]
objc2 = "0.5"
objc2-foundation = "0.2"
objc2-core-motion = "0.2"
block2 = "0.5"
```

**Benefits over hand-written `objc` crate usage:**

| Hand-written `objc` | `objc2` ecosystem |
|---------------------|-------------------|
| `msg_send![obj, isAccelerometerAvailable]` | `obj.isAccelerometerAvailable()` |
| Selector typos compile | Type-checked methods |
| Manual memory management | ARC-like safety |
| Guess struct layouts | Generated from headers |
| Custom generator needed | Apple maintains compatibility |

### 2.2 CoreMotion Usage

```rust
// src/platform/ios/coremotion.rs

use objc2::rc::Retained;
use objc2_core_motion::{
    CMMotionManager, CMAccelerometerData, CMDeviceMotion,
    CMAcceleration, CMRotationRate,
};
use objc2_foundation::{NSOperationQueue, NSError};
use block2::RcBlock;

use crate::types::{RawSample, CaptureRate, SensorError};
use crossbeam_channel::Sender;

pub struct IosSensorBackend {
    manager: Retained<CMMotionManager>,
    queue: Retained<NSOperationQueue>,
    sample_tx: Sender<RawSample>,
    seq: AtomicU64,
    
    // Retained blocks to prevent deallocation
    accel_block: Option<RcBlock<(*mut CMAccelerometerData, *mut NSError), ()>>,
    motion_block: Option<RcBlock<(*mut CMDeviceMotion, *mut NSError), ()>>,
}

impl IosSensorBackend {
    pub fn new(sample_tx: Sender<RawSample>) -> Result<Self, SensorError> {
        let manager = CMMotionManager::new();
        
        if !manager.isAccelerometerAvailable() {
            return Err(SensorError::NoAccelerometer);
        }
        
        let queue = unsafe {
            let q = NSOperationQueue::new();
            q.setQualityOfService(NSQualityOfServiceUserInteractive);
            q
        };
        
        Ok(Self {
            manager,
            queue,
            sample_tx,
            seq: AtomicU64::new(0),
            accel_block: None,
            motion_block: None,
        })
    }
    
    pub fn capabilities(&self) -> SensorCapabilities {
        SensorCapabilities {
            platform: Platform::Ios,
            accel_max_hz: 100.0,  // iOS caps at 100Hz
            accel_resolution: 0.001,
            has_gyro: self.manager.isGyroAvailable(),
            gyro_max_hz: if self.manager.isGyroAvailable() { Some(100.0) } else { None },
            has_device_motion: self.manager.isDeviceMotionAvailable(),
            has_direct_channel: false,
            direct_channel_max_hz: None,
            fifo_size: None,
            ios_version: Some(ios_version_string()),
            has_headphone_motion: check_headphone_motion(),
            has_absolute_altitude: true,  // iOS 15+
        }
    }
    
    pub fn start(&mut self, rate: CaptureRate) -> Result<(), SensorError> {
        let interval = 1.0 / rate.nominal_hz() as f64;
        self.manager.setAccelerometerUpdateInterval(interval);
        
        let tx = self.sample_tx.clone();
        let seq = Arc::new(AtomicU64::new(0));
        let seq_clone = seq.clone();
        
        let block = RcBlock::new(move |data: *mut CMAccelerometerData, error: *mut NSError| {
            if data.is_null() { return; }
            
            let data = unsafe { &*data };
            let accel: CMAcceleration = data.acceleration();
            let timestamp = data.timestamp();
            
            let sample = RawSample {
                seq: seq_clone.fetch_add(1, Ordering::Relaxed),
                sensor_ns: (timestamp * 1e9) as i64,
                system_ns: system_time_ns(),
                ax: (accel.x * GRAVITY_MS2) as f32,
                ay: (accel.y * GRAVITY_MS2) as f32,
                az: (accel.z * GRAVITY_MS2) as f32,
                gx: f32::NAN,
                gy: f32::NAN,
                gz: f32::NAN,
            };
            
            let _ = tx.try_send(sample);
        });
        
        self.accel_block = Some(block.clone());
        
        unsafe {
            self.manager.startAccelerometerUpdatesToQueue_withHandler(
                &self.queue,
                &block,
            );
        }
        
        self.seq = seq;
        Ok(())
    }
    
    pub fn stop(&mut self) {
        self.manager.stopAccelerometerUpdates();
        self.manager.stopDeviceMotionUpdates();
        self.accel_block = None;
        self.motion_block = None;
    }
}

impl Drop for IosSensorBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

const GRAVITY_MS2: f64 = 9.80665;

fn system_time_ns() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

fn ios_version_string() -> String {
    // UIDevice.currentDevice.systemVersion
    use objc2_ui_kit::UIDevice;
    let device = UIDevice::currentDevice();
    device.systemVersion().to_string()
}

#[cfg(feature = "ios17")]
fn check_headphone_motion() -> bool {
    use objc2_core_motion::CMHeadphoneMotionManager;
    CMHeadphoneMotionManager::authorizationStatus() != CMAuthorizationStatusDenied
        && CMHeadphoneMotionManager::isDeviceMotionAvailable()
}

#[cfg(not(feature = "ios17"))]
fn check_headphone_motion() -> bool {
    false
}
```

### 2.3 Version Availability

The `objc2-core-motion` crate tracks API availability via Cargo features:

```toml
[target.'cfg(target_os = "ios")'.dependencies]
objc2-core-motion = { version = "0.2", features = ["CMMotionManager", "CMDeviceMotion"] }

# Enable iOS 17+ APIs
[target.'cfg(all(target_os = "ios", feature = "ios17"))'.dependencies]
objc2-core-motion = { version = "0.2", features = ["CMHeadphoneMotionManager"] }
```

Runtime version checks still needed for graceful degradation:

```rust
use objc2_foundation::NSProcessInfo;

fn ios_version() -> (u64, u64, u64) {
    let info = NSProcessInfo::processInfo();
    let version = info.operatingSystemVersion();
    (version.majorVersion as u64, version.minorVersion as u64, version.patchVersion as u64)
}

fn supports_headphone_motion() -> bool {
    let (major, _, _) = ios_version();
    major >= 17
}
```

### 2.4 Testing

Since bindings are generated from Apple's headers, testing focuses on:

| Test Type | Purpose |
|-----------|---------|
| Simulator | Verify linking, initialization, lifecycle |
| Device | Verify actual sensor data flow |
| Version matrix | Ensure graceful degradation on older iOS |

No need to verify selectors exist—`objc2` guarantees they match the SDK.

---

## 3. Sensor Access

### 3.1 Android: Rust-Native via NDK

Android uses the NDK sensor API directly from Rust. See §3.1 in v0.4 spec (unchanged).

### 3.2 iOS: Type-Safe via `objc2` Ecosystem

iOS uses the `objc2-core-motion` crate for pre-generated, type-safe CoreMotion bindings. See §2.1-2.4 for implementation details.

### 3.3 Data Flow (Unified)

```mermaid
sequenceDiagram
    participant HW as Hardware Sensor
    participant Backend as Platform Backend<br/>(NDK / objc)
    participant Chan as Channel
    participant Ingest as Ingest Pipeline
    participant Detector as Ride Detector
    participant Codec as Session Codec
    participant Platform as Platform Storage

    HW->>Backend: sensor event
    Backend->>Chan: try_send(RawSample)
    Chan->>Ingest: recv()
    Ingest->>Detector: ProcessedSample
    
    alt Ride Complete
        Detector->>Codec: finalize session
        Codec->>Platform: encoded bytes via UniFFI
        Platform->>Platform: persist to Room/CoreData
    end
```

---

## 4. UniFFI API Surface

### 4.1 Core Control

```rust
/// Initialize the sensor library
#[uniffi::export]
pub fn init(config: Config) -> Result<Arc<TrackRecordCore>, InitError>;

#[derive(uniffi::Object)]
pub struct TrackRecordCore { /* ... */ }

#[uniffi::export]
impl TrackRecordCore {
    /// Start sensor capture
    pub fn start(&self) -> Result<(), SensorError>;
    
    /// Stop all capture  
    pub fn stop(&self);
    
    /// Force a specific capture rate
    pub fn force_rate(&self, rate: CaptureRate);
    
    /// Get current state
    pub fn state(&self) -> RideState;
    
    /// Get current capture rate
    pub fn capture_rate(&self) -> CaptureRate;
    
    /// Get sensor capabilities
    pub fn capabilities(&self) -> SensorCapabilities;
    
    /// Verify iOS API surface (iOS only, no-op on Android)
    /// Returns Ok(()) if all generated selectors exist at runtime
    pub fn verify_api(&self) -> Result<(), ApiError>;
}
```

### 4.2 Live Data Subscription

```rust
#[uniffi::export(callback_interface)]
pub trait LiveDataCallback: Send + Sync {
    fn on_sample(&self, sample: LiveSample);
    fn on_state_change(&self, old: RideState, new: RideState);
    fn on_ride_complete(&self, session: CompletedSession);
}

/// Completed session with file path (not raw bytes)
#[derive(uniffi::Record)]
pub struct CompletedSession {
    /// Unique session identifier
    pub id: String,
    /// Path to binary session file (platform-appropriate location)
    pub data_path: String,
    /// Quick-access metadata (avoid parsing file for list views)
    pub meta: SessionMeta,
}

#[derive(uniffi::Record)]
pub struct LiveSample {
    pub time_s: f32,
    pub g_total: f32,
    pub g_vertical: f32,
    pub g_lateral: f32,
    pub state: RideState,
    pub sample_count: u64,
}

#[uniffi::export]
impl TrackRecordCore {
    pub fn subscribe_live(&self, callback: Box<dyn LiveDataCallback>) -> u64;
    pub fn unsubscribe_live(&self, subscription_id: u64);
}
```

### 4.3 Session Storage (File-Based)

Rust writes session data to files, returns paths. Platform manages the files.

**Why file paths instead of `Vec<u8>`:**

| `Vec<u8>` across FFI | File path |
|---------------------|-----------|
| Copies megabytes through FFI | Zero-copy, platform reads directly |
| Lost if app crashes mid-transfer | Persisted immediately |
| Memory pressure on large sessions | Memory-mapped if needed |
| Platform must re-serialize to store | File ready for storage/backup |

```rust
/// Configuration for session storage
#[derive(uniffi::Record)]
pub struct StorageConfig {
    /// Directory for session files (platform provides app-specific path)
    /// Android: context.filesDir or context.getExternalFilesDir(null)
    /// iOS: FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)
    pub sessions_dir: String,
    
    /// Directory for in-progress capture (survives crashes)
    pub pending_dir: String,
    
    /// Directory for export output
    pub export_dir: String,
}

#[uniffi::export]
impl TrackRecordCore {
    /// Initialize with platform-provided directories
    pub fn init(config: Config, storage: StorageConfig) -> Result<Arc<Self>, InitError>;
}

/// Session metadata (extracted from file for quick access)
#[derive(uniffi::Record)]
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

/// Completed session delivered via callback
#[derive(uniffi::Record)]
pub struct CompletedSession {
    /// Unique session identifier
    pub id: String,
    /// Absolute path to session file: {sessions_dir}/{id}.trs
    pub data_path: String,
    /// Metadata for immediate UI display
    pub meta: SessionMeta,
}

/// Full session stats (computed on demand)
#[derive(uniffi::Record)]
pub struct SessionStats {
    pub meta: SessionMeta,
    pub max_vertical_g: f32,
    pub max_lateral_g: f32,
    pub peak_moments: Vec<PeakMoment>,
    pub segments: Vec<RideSegment>,
}

#[uniffi::export]
impl TrackRecordCore {
    /// Read metadata from session file (fast, for list views)
    pub fn read_session_meta(&self, path: &str) -> Result<SessionMeta, CodecError>;
    
    /// Compute full stats from session file (slower, for detail view)
    pub fn read_session_stats(&self, path: &str) -> Result<SessionStats, CodecError>;
    
    /// List pending sessions (crash recovery)
    /// Returns paths to incomplete sessions in pending_dir
    pub fn list_pending_sessions(&self) -> Vec<String>;
    
    /// Finalize a pending session (move to sessions_dir)
    pub fn finalize_pending(&self, pending_path: &str) -> Result<CompletedSession, StorageError>;
    
    /// Delete a session file
    pub fn delete_session(&self, path: &str) -> Result<(), StorageError>;
}

#[derive(uniffi::Record)]
pub struct PeakMoment {
    pub time_s: f32,
    pub g_value: f32,
    pub moment_type: PeakType,
}

#[derive(uniffi::Enum)]
pub enum PeakType {
    MaxPositive,
    MaxNegative,
    MaxLateral,
}

#[derive(uniffi::Record)]
pub struct RideSegment {
    pub start_s: f32,
    pub end_s: f32,
    pub segment_type: SegmentType,
}

#[derive(uniffi::Enum)]
pub enum SegmentType {
    Lift,
    Drop,
    Element,
    Brake,
}
```

### 4.4 Session File Format

```
.trs file (Track Record Session)
┌──────────────────────────────────────┐
│ Magic: "TRS\0" (4 bytes)             │
│ Version: u16                         │
│ Header length: u32                   │
├──────────────────────────────────────┤
│ Header (MessagePack):                │
│   - id: String                       │
│   - started_at: i64                  │
│   - ended_at: i64                    │
│   - sample_count: u64                │
│   - capture_rate: u8                 │
│   - has_gyro: bool                   │
│   - checksum: u32                    │
├──────────────────────────────────────┤
│ Sample data (raw binary):            │
│   - Packed RawSample structs         │
│   - Or compressed with LZ4           │
└──────────────────────────────────────┘
```

**Design choices:**
- Header is small, fast to read for list views
- Samples are raw/compressed for size efficiency
- Checksum validates integrity
- Version field enables format evolution

### 4.5 Export

Rust writes export files, returns paths. Platform shares them.

```rust
#[derive(uniffi::Enum)]
pub enum ExportFormat {
    Csv,
    CsvDecimated,  // 10Hz for smaller files
    Gpx,
    Json,
    Binary,        // Raw .trs copy
}

#[derive(uniffi::Record)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub include_raw_timestamps: bool,
    pub coordinate_frame: CoordinateFrame,
    /// For GPX: optional location data from platform
    pub location: Option<Location>,
}

#[derive(uniffi::Record)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
    pub name: Option<String>,
}

#[derive(uniffi::Record)]
pub struct ExportResult {
    /// Path to exported file in export_dir
    pub path: String,
    /// File size in bytes
    pub size: u64,
    /// MIME type for sharing
    pub mime_type: String,
}

#[uniffi::export]
impl TrackRecordCore {
    /// Export session to file, return path
    pub fn export_session(
        &self,
        session_path: &str,
        options: ExportOptions,
    ) -> Result<ExportResult, ExportError>;
    
    /// Get appropriate file extension for format
    pub fn export_extension(&self, format: ExportFormat) -> String;
    
    /// Get MIME type for format
    pub fn export_mime_type(&self, format: ExportFormat) -> String;
    
    /// Clean up export files older than given age
    pub fn cleanup_exports(&self, max_age_seconds: u64) -> u32;
}
```

---

## 5. Platform Layer

### 5.1 Android (Kotlin)

```kotlin
// Session entity for Room database - stores PATH, not bytes
@Entity(tableName = "sessions")
data class SessionEntity(
    @PrimaryKey val id: String,
    val startedAt: Long,
    val endedAt: Long,
    val durationMs: Long,
    val sampleCount: Long,
    val maxG: Float,
    val minG: Float,
    
    // Path to .trs file (Rust owns the file, Room tracks metadata)
    val dataPath: String,
    
    // User-editable metadata
    var rideName: String? = null,
    var parkName: String? = null,
    var notes: String? = null,
    var latitude: Double? = null,
    var longitude: Double? = null,
    
    // Sync state
    var cloudId: String? = null,
    var syncedAt: Long? = null,
)

@Dao
interface SessionDao {
    @Query("SELECT * FROM sessions ORDER BY startedAt DESC")
    fun getAllSessions(): Flow<List<SessionEntity>>
    
    @Query("SELECT * FROM sessions WHERE id = :id")
    suspend fun getSession(id: String): SessionEntity?
    
    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(session: SessionEntity)
    
    @Query("DELETE FROM sessions WHERE id = :id")
    suspend fun delete(id: String)
    
    @Query("SELECT * FROM sessions WHERE cloudId IS NULL")
    suspend fun getUnsyncedSessions(): List<SessionEntity>
}

// Service handling sensor capture
class TrackRecordService : Service() {
    private lateinit var core: TrackRecordCore
    private lateinit var db: AppDatabase
    
    override fun onCreate() {
        super.onCreate()
        
        // Provide platform-appropriate directories to Rust
        val storageConfig = StorageConfig(
            sessionsDir = File(filesDir, "sessions").apply { mkdirs() }.absolutePath,
            pendingDir = File(filesDir, "pending").apply { mkdirs() }.absolutePath,
            exportDir = File(cacheDir, "exports").apply { mkdirs() }.absolutePath,
        )
        
        core = TrackRecordCore.init(Config(), storageConfig)
        
        // Check for pending sessions from previous crash
        recoverPendingSessions()
    }
    
    private fun recoverPendingSessions() {
        lifecycleScope.launch {
            for (pendingPath in core.listPendingSessions()) {
                try {
                    val completed = core.finalizePending(pendingPath)
                    saveSession(completed)
                } catch (e: Exception) {
                    Log.e(TAG, "Failed to recover pending session: $pendingPath", e)
                }
            }
        }
    }
    
    private val liveCallback = object : LiveDataCallback {
        override fun onSample(sample: LiveSample) {
            updateNotification(sample)
            broadcastSample(sample)
        }
        
        override fun onStateChange(old: RideState, new: RideState) {
            handleStateChange(old, new)
        }
        
        override fun onRideComplete(session: CompletedSession) {
            // Rust already wrote the file, we just track it in Room
            lifecycleScope.launch {
                saveSession(session)
            }
        }
    }
    
    private suspend fun saveSession(session: CompletedSession) {
        val location = getLastKnownLocation()
        
        val entity = SessionEntity(
            id = session.id,
            startedAt = session.meta.startedAt,
            endedAt = session.meta.endedAt,
            durationMs = session.meta.durationMs,
            sampleCount = session.meta.sampleCount,
            maxG = session.meta.maxG,
            minG = session.meta.minG,
            dataPath = session.dataPath,  // Just store the path
            latitude = location?.latitude,
            longitude = location?.longitude,
        )
        
        db.sessionDao().insert(entity)
        scheduleSyncWork()
    }
    
    private fun scheduleSyncWork() {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(NetworkType.CONNECTED)
                    .build()
            )
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 1, TimeUnit.MINUTES)
            .build()
        
        WorkManager.getInstance(this).enqueue(request)
    }
    
    companion object {
        private const val TAG = "TrackRecordService"
    }
}

// Background sync worker
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    
    override suspend fun doWork(): Result {
        val db = AppDatabase.getInstance(applicationContext)
        val unsynced = db.sessionDao().getUnsyncedSessions()
        
        for (session in unsynced) {
            try {
                val cloudId = uploadToFirebase(session)
                db.sessionDao().markSynced(session.id, cloudId)
            } catch (e: Exception) {
                return Result.retry()
            }
        }
        
        return Result.success()
    }
    
    private suspend fun uploadToFirebase(session: SessionEntity): String {
        val user = Firebase.auth.currentUser ?: throw NotAuthenticatedException()
        
        val docRef = Firebase.firestore
            .collection("users")
            .document(user.uid)
            .collection("sessions")
            .document(session.id)
        
        docRef.set(mapOf(
            "startedAt" to session.startedAt,
            "endedAt" to session.endedAt,
            "maxG" to session.maxG,
            "rideName" to session.rideName,
            "parkName" to session.parkName,
        )).await()
        
        // Upload session file to Cloud Storage
        val sessionFile = File(session.dataPath)
        val storageRef = Firebase.storage.reference
            .child("users/${user.uid}/sessions/${session.id}.trs")
        storageRef.putFile(Uri.fromFile(sessionFile)).await()
        
        return docRef.id
    }
}

// Export and share
class ExportManager(
    private val context: Context,
    private val core: TrackRecordCore
) {
    suspend fun exportAndShare(session: SessionEntity, format: ExportFormat) {
        val options = ExportOptions(
            format = format,
            includeRawTimestamps = false,
            coordinateFrame = CoordinateFrame.DEVICE,
            location = session.latitude?.let { lat ->
                session.longitude?.let { lon ->
                    Location(lat, lon, null, session.parkName)
                }
            }
        )
        
        // Rust writes export file, returns path
        val result = core.exportSession(session.dataPath, options)
        
        val uri = FileProvider.getUriForFile(
            context,
            "${context.packageName}.provider",
            File(result.path)
        )
        
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = result.mimeType
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        
        context.startActivity(Intent.createChooser(intent, "Share ride data"))
    }
}
```

### 5.2 iOS (Swift)

```swift
import CoreData
import CloudKit

// Core Data entity - stores PATH, not bytes
@objc(SessionEntity)
public class SessionEntity: NSManagedObject {
    @NSManaged public var id: String
    @NSManaged public var startedAt: Date
    @NSManaged public var endedAt: Date
    @NSManaged public var durationMs: Int64
    @NSManaged public var sampleCount: Int64
    @NSManaged public var maxG: Float
    @NSManaged public var minG: Float
    
    // Path to .trs file
    @NSManaged public var dataPath: String
    
    @NSManaged public var rideName: String?
    @NSManaged public var parkName: String?
    @NSManaged public var notes: String?
    @NSManaged public var latitude: NSNumber?
    @NSManaged public var longitude: NSNumber?
    
    @NSManaged public var cloudRecordId: String?
    @NSManaged public var syncedAt: Date?
}

// Manager handling capture lifecycle and storage
class TrackRecordManager: ObservableObject {
    private let core: TrackRecordCore
    private let persistenceController: PersistenceController
    private var liveSubscription: UInt64 = 0
    
    @Published var currentState: RideState = .idle
    @Published var currentSample: LiveSample?
    @Published var sessions: [SessionEntity] = []
    
    init() throws {
        // Get platform-appropriate directories
        let documentsDir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
        let cachesDir = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first!
        
        let storageConfig = StorageConfig(
            sessionsDir: documentsDir.appendingPathComponent("sessions").path,
            pendingDir: documentsDir.appendingPathComponent("pending").path,
            exportDir: cachesDir.appendingPathComponent("exports").path
        )
        
        // Create directories
        try? FileManager.default.createDirectory(atPath: storageConfig.sessionsDir, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(atPath: storageConfig.pendingDir, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(atPath: storageConfig.exportDir, withIntermediateDirectories: true)
        
        let core = try TrackRecord.initialize(config: Config(), storage: storageConfig)
        
        self.core = core
        self.persistenceController = PersistenceController.shared
        
        // Recover any pending sessions from previous crash
        recoverPendingSessions()
        fetchSessions()
    }
    
    private func recoverPendingSessions() {
        for pendingPath in core.listPendingSessions() {
            do {
                let completed = try core.finalizePending(pendingPath: pendingPath)
                saveSession(completed)
            } catch {
                print("Failed to recover pending session: \(pendingPath), error: \(error)")
            }
        }
    }
    
    func startCapture() throws {
        liveSubscription = core.subscribeLive(callback: self)
        try core.start()
    }
    
    func stopCapture() {
        core.stop()
        core.unsubscribeLive(subscriptionId: liveSubscription)
    }
    
    private func saveSession(_ session: CompletedSession) {
        let context = persistenceController.container.viewContext
        
        let entity = SessionEntity(context: context)
        entity.id = session.id
        entity.startedAt = Date(timeIntervalSince1970: TimeInterval(session.meta.startedAt) / 1000)
        entity.endedAt = Date(timeIntervalSince1970: TimeInterval(session.meta.endedAt) / 1000)
        entity.durationMs = Int64(session.meta.durationMs)
        entity.sampleCount = Int64(session.meta.sampleCount)
        entity.maxG = session.meta.maxG
        entity.minG = session.meta.minG
        entity.dataPath = session.dataPath  // Store path, not bytes
        
        if let location = LocationManager.shared.lastLocation {
            entity.latitude = NSNumber(value: location.coordinate.latitude)
            entity.longitude = NSNumber(value: location.coordinate.longitude)
        }
        
        try? context.save()
        scheduleCloudSync()
    }
    
    private func scheduleCloudSync() {
        let request = BGProcessingTaskRequest(identifier: "com.trackrecord.sync")
        request.requiresNetworkConnectivity = true
        request.requiresExternalPower = false
        
        try? BGTaskScheduler.shared.submit(request)
    }
    
    // Export handling - Rust writes file, returns path
    func export(session: SessionEntity, format: ExportFormat) throws -> URL {
        let options = ExportOptions(
            format: format,
            includeRawTimestamps: false,
            coordinateFrame: .device,
            location: session.latitude.flatMap { lat in
                session.longitude.map { lon in
                    Location(
                        latitude: lat.doubleValue,
                        longitude: lon.doubleValue,
                        altitude: nil,
                        name: session.parkName
                    )
                }
            }
        )
        
        let result = try core.exportSession(
            sessionPath: session.dataPath,
            options: options
        )
        
        return URL(fileURLWithPath: result.path)
    }
    
    func share(session: SessionEntity, format: ExportFormat) async throws {
        let url = try export(session: session, format: format)
        
        await MainActor.run {
            let activityVC = UIActivityViewController(
                activityItems: [url],
                applicationActivities: nil
            )
            
            UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .first?.windows.first?.rootViewController?
                .present(activityVC, animated: true)
        }
    }
}

extension TrackRecordManager: LiveDataCallback {
    func onSample(sample: LiveSample) {
        DispatchQueue.main.async {
            self.currentSample = sample
        }
    }
    
    func onStateChange(old: RideState, new: RideState) {
        DispatchQueue.main.async {
            self.currentState = new
        }
    }
    
    func onRideComplete(session: CompletedSession) {
        DispatchQueue.main.async {
            self.saveSession(session)
            self.showRideCompleteNotification()
        }
    }
}

// CloudKit sync
class CloudSyncManager {
    private let container = CKContainer(identifier: "iCloud.com.trackrecord")
    private let database: CKDatabase
    
    init() {
        database = container.privateCloudDatabase
    }
    
    func syncSession(_ session: SessionEntity) async throws {
        let recordId = CKRecord.ID(recordName: session.id)
        let record = CKRecord(recordType: "Session", recordID: recordId)
        
        record["startedAt"] = session.startedAt
        record["endedAt"] = session.endedAt
        record["maxG"] = session.maxG
        record["rideName"] = session.rideName
        record["parkName"] = session.parkName
        
        // Upload session file as CKAsset
        let fileURL = URL(fileURLWithPath: session.dataPath)
        record["sessionData"] = CKAsset(fileURL: fileURL)
        
        try await database.save(record)
    }
}
```

---

## 6. Data Types

### 6.1 State Types

```mermaid
stateDiagram-v2
    [*] --> Idle
    
    Idle --> Detecting : motion_threshold_exceeded
    Detecting --> Idle : timeout / false_positive
    Detecting --> Active : ride_signature_confirmed
    Active --> Braking : deceleration_detected
    Active --> Complete : motion_stopped
    Braking --> Complete : sustained_low_motion
    Braking --> Active : acceleration_resumed
    Complete --> Idle : session_finalized
    
    Complete --> [*]
```

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RideState {
    Idle,
    Detecting,
    Active,
    Braking,
    Complete,
}

// Discriminant spacing: 16 (2^4) apart for forward compatibility
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
#[repr(u8)]
pub enum CaptureRate {
    UltraLow  = 0,    // 20 Hz
    Low       = 16,   // 50 Hz
    Standard  = 32,   // 200 Hz
    Maximum   = 48,   // 800 Hz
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
```

### 6.2 Sensor Capabilities

```rust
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
    
    // iOS-specific (version-gated)
    pub ios_version: Option<String>,       // e.g., "17.2.1"
    pub has_headphone_motion: bool,        // iOS 14+ (gated on 17)
    pub has_absolute_altitude: bool,       // iOS 15+
}

/// Error from runtime API verification
#[derive(Clone, Debug)]
pub enum ApiError {
    MissingClass(String),
    MissingSelector { class: String, selector: String },
    UnsupportedVersion { required: String, actual: String },
}

#[derive(Clone, Copy, Debug, uniffi::Enum)]
pub enum Platform {
    Android,
    Ios,
}
```

---

## 7. Summary

### 7.1 Key Design Decisions

| Decision | Choice | Rationale |
|----------|--------|-----------|
| Android sensor access | Rust-native NDK | Zero FFI overhead |
| iOS sensor access | Rust-native via `objc2` | Type-safe, maintained bindings |
| iOS bindings | `objc2-core-motion` crate | Pre-generated from Apple headers |
| iOS multi-version | Cargo features + runtime checks | Single binary supports iOS 15-18 |
| Session output | **File paths, not `Vec<u8>`** | Zero-copy, crash recovery, efficient |
| Session storage | Platform (Room/Core Data) | Native backup, sync, encryption |
| Cloud sync | Platform (Firebase/CloudKit) | Native auth, background scheduling |
| Export generation | Rust writes files | Platform just shares them |
| Enum discriminants | 16 (2⁴) apart | Forward compatibility |

### 7.2 Data Flow Summary

```mermaid
flowchart LR
    sensor["Sensor"] --> ingest["Rust Ingest"]
    ingest --> detect["Rust Detection"]
    detect --> writer["Rust File Writer"]
    writer -->|".trs file path"| storage["Platform Storage<br/>(tracks paths)"]
    storage --> cloud["Platform Cloud<br/>(uploads files)"]
    
    detect --> live["Rust Live Publisher"]
    live -->|"UniFFI"| ui["Platform UI"]
    
    writer --> export["Rust Export"]
    export -->|"file path"| share["Platform Share"]
```

### 7.3 iOS Bindings

Using `objc2` ecosystem - no custom generator needed:

```toml
[dependencies]
objc2 = "0.5"
objc2-core-motion = "0.2"
objc2-foundation = "0.2"
```

Benefits over hand-written:
- Type-checked method calls
- ARC-like memory safety
- Generated from Apple headers
- Maintained by community

### 7.4 File-Based Session Storage

| Aspect | `Vec<u8>` across FFI | File path |
|--------|---------------------|-----------|
| Large sessions | Copies megabytes | Zero-copy |
| Crash mid-ride | Lost | File persisted |
| Memory pressure | High | Low (memory-map) |
| Cloud upload | Re-serialize | Direct upload |

Rust writes `.trs` files to platform-provided directories. Platform stores metadata + path in Room/Core Data.

### 7.5 Testing Requirements

| Component | Test Type | CI Gate |
|-----------|-----------|---------|
| Android NDK | Integration | Must pass |
| iOS objc2 | Simulator + device | Must pass |
| iOS version matrix | iOS 15, 16, 17, 18 | Must pass all |
| File codec | Round-trip | Must pass |
| Export formats | Validation | Must pass |
| Crash recovery | Pending session finalization | Must pass |

### 7.6 Open Questions

1. **Background limits**: iOS background execution limits may require location updates as keep-alive
2. **Direct channel gyro**: Android direct channel doesn't fuse gyro - acceptable?
3. **Codec versioning**: How to handle `.trs` format evolution?
4. **File cleanup**: When to garbage-collect orphaned session files?
4. **iOS beta testing**: How early to test against iOS betas for API changes?

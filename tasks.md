# Tasks - Tasks

## In Progress

- [ ] Implement Android NDK sensor backend (ASensorManager, ASensorEventQueue)

## To Do

- [ ] Implement Android direct channel support (AHardwareBuffer)
- [ ] Implement iOS CoreMotion backend using objc2-core-motion
- [ ] Implement iOS version detection and feature gating
- [ ] Implement crash recovery (pending session finalization)

## Backlog


## Done

- [x] Set up Rust crate structure (Cargo.toml, lib.rs, module hierarchy)
- [x] Implement core types module (RawSample, RideState, CaptureRate, SensorCapabilities)
- [x] Define error types (SensorError, CodecError, StorageError, ExportError, InitError, ApiError)
- [x] Define configuration types (Config, StorageConfig)
- [x] Define output types (SessionMeta, CompletedSession, LiveSample, SessionStats, PeakMoment, RideSegment)
- [x] Create platform sensor abstraction trait
- [x] Build ingest buffer (ring buffer with pre-allocated memory)
- [x] Implement dejitter module (timestamp correction)
- [x] Build ride detector state machine (Idle → Detecting → Active → Braking → Complete)
- [x] Implement signal processing module
- [x] Create file-based session storage writer
- [x] Implement .trs codec (encode/decode with MessagePack header)
- [x] Build export module (CSV, GPX, JSON, Binary formats)
- [x] Implement live data publisher with callback interface
- [x] Implement TrackRecordCore main API object (wraps all subsystems)
- [x] Set up crossbeam channels for inter-thread sample passing
- [x] Set up UniFFI bindings and generate UDL file
- [x] Refactor TrackRecordCore to use IoC pattern with injectable backend factory
- [x] Create MockSensorBackend for testing
- [x] Add integration tests for full pipeline (sensor → dejitter → detector → storage)
- [x] Add integration tests for session lifecycle (start → record → complete → export)
- [x] Add property-based tests for codec round-trip
- [x] Add stress tests for ingest buffer under load
- [x] Implement Android JNI initialization and exports (jni.rs)
- [x] Add comprehensive tests (codec round-trip, export validation, state machine)

## Reminders

- Sub-10ms ingest latency required - prevent sample loss at 800Hz
- No runtime allocation in hot path - use pre-allocated buffers
- Rust-native sensor access eliminates FFI overhead on hot path
- File paths (not Vec<u8>) across FFI for zero-copy and crash recovery

## Notes

- OPEN: iOS background execution limits - may need location updates as keep-alive
- OPEN: Android direct channel doesn't fuse gyro - acceptable?
- OPEN: .trs codec versioning - how to handle format evolution?
- OPEN: File cleanup - when to garbage-collect orphaned session files?
- OPEN: iOS beta testing - how early to test against iOS betas?

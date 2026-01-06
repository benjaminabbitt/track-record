# Track Record Sensor Library

Rust library for high-frequency inertial sensor capture on mobile devices. Primary use case: roller coaster force logging.

## Core Constraints

| Constraint | Requirement |
|------------|-------------|
| Ingest latency | < 10ms (prevent sample loss at 800Hz) |
| Memory | Pre-allocated buffers, no runtime allocation in hot path |
| User interaction | None during capture (device inaccessible) |
| Data integrity | Paramount; processing latency acceptable |

## Architecture Decisions

### Sensor Access
- **Android**: Rust-native via NDK (`ASensorManager`, `ASensorEventQueue`)
- **iOS**: Rust-native via `objc2-core-motion` crate (type-safe, generated bindings)
- **Rationale**: Eliminates FFI overhead on hot path

### Data Passing Across FFI
- **Use file paths, NOT `Vec<u8>`**
- Rust writes `.trs` files → returns path → platform stores metadata + path
- Benefits: zero-copy, crash recovery, no memory pressure on large sessions

### Storage Responsibility Split
| Rust Core | Platform Layer |
|-----------|----------------|
| Sensor access (NDK/objc) | Permissions |
| Sample processing | — |
| Ride detection | — |
| Session encoding | — |
| Export format generation | Save/share files |
| — | Session storage (Room/Core Data) |
| — | Cloud sync (Firebase/CloudKit) |
| — | Auth, background scheduling |

## Crate Structure

```
trackrecord-sensor/
├── src/
│   ├── lib.rs              # Public API, UniFFI exports
│   ├── platform/
│   │   ├── mod.rs          # Platform sensor trait
│   │   ├── android/        # NDK, direct channel, JNI
│   │   └── ios/            # objc2 CoreMotion
│   ├── ingest.rs           # Ring buffer
│   ├── dejitter.rs         # Timestamp correction
│   ├── detector.rs         # Ride state machine
│   ├── processing.rs       # Signal analysis
│   ├── storage.rs          # File-based session writer
│   ├── codec.rs            # .trs format
│   ├── export.rs           # GPX, CSV, JSON
│   ├── live.rs             # Real-time subscription
│   └── types.rs            # Shared types
└── uniffi/
    └── trackrecord.udl
```

## State Machine

```
Idle → Detecting → Active → Braking → Complete → Idle
         ↓            ↑        ↓
      (timeout)    (accel)  (motion stopped)
```

Transitions:
- `Idle → Detecting`: motion threshold exceeded
- `Detecting → Idle`: timeout / false positive
- `Detecting → Active`: ride signature confirmed
- `Active → Braking`: deceleration detected
- `Braking → Active`: acceleration resumed
- `Active/Braking → Complete`: sustained low motion
- `Complete → Idle`: session finalized

## .trs File Format

```
┌─────────────────────────────────┐
│ Magic: "TRS\0" (4 bytes)        │
│ Version: u16                    │
│ Header length: u32              │
├─────────────────────────────────┤
│ Header (MessagePack):           │
│   id, started_at, ended_at,     │
│   sample_count, capture_rate,   │
│   has_gyro, checksum            │
├─────────────────────────────────┤
│ Sample data (raw/LZ4 compressed)│
└─────────────────────────────────┘
```

## Capture Rates

| Rate | Hz | Delay (μs) | Discriminant |
|------|-----|------------|--------------|
| UltraLow | 20 | 50,000 | 0 |
| Low | 50 | 20,000 | 16 |
| Standard | 200 | 5,000 | 32 |
| Maximum | 800 | 1,250 | 48 |

Discriminants spaced 16 apart for forward compatibility.

## iOS Considerations

- Max sensor rate: 100Hz (hardware limit)
- Use `objc2`, `objc2-core-motion`, `objc2-foundation`, `block2` crates
- Runtime version checks for graceful degradation
- Cargo features for version-gated APIs (e.g., `ios17` for headphone motion)

## Android Considerations

- Direct channel for lowest latency (when available)
- Direct channel doesn't fuse gyro data
- FIFO batching available on some devices

## Key Dependencies

```toml
crossbeam-channel  # Inter-thread sample passing
rmp-serde          # MessagePack for headers
lz4                # Sample compression
uniffi             # Kotlin/Swift bindings

# iOS only
objc2 = "0.5"
objc2-core-motion = "0.2"
objc2-foundation = "0.2"
block2 = "0.5"
```

## Open Questions

1. **iOS background limits**: May need location updates as keep-alive
2. **Direct channel gyro**: Android direct channel doesn't fuse gyro - acceptable?
3. **Codec versioning**: Strategy for .trs format evolution
4. **File cleanup**: When to garbage-collect orphaned session files
5. **iOS beta testing**: How early to test against iOS betas for API changes

## Testing Strategy

| Component | Test Type |
|-----------|-----------|
| Codec | Round-trip encode/decode |
| Export formats | Output validation |
| State machine | Transition coverage |
| iOS bindings | Simulator + device |
| Android NDK | Integration |
| Crash recovery | Pending session finalization |

## Task Tracking

Tasks tracked in `tasks.md` via MCP tasks tool.

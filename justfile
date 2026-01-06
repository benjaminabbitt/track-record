# Track Record Sensor Library - Build Tasks

TOP := `pwd`

# Default: run tests
default: test

# Run all tests
test:
    cargo test

# Check compilation without building
check:
    cargo check

# Build debug
build:
    cargo build

# Build release
release:
    cargo build --release

# Run clippy lints
lint:
    cargo clippy -- -D warnings

# Format code
fmt:
    cargo fmt

# Format check (no changes)
fmt-check:
    cargo fmt -- --check

# Generate Kotlin bindings
bindings-kotlin: build
    mkdir -p {{TOP}}/bindings/kotlin
    cargo run --bin uniffi-bindgen generate \
        --library target/debug/libtrackrecord_sensor.so \
        --language kotlin \
        --out-dir bindings/kotlin

# Generate Swift bindings
bindings-swift: build
    mkdir -p {{TOP}}/bindings/swift
    cargo run --bin uniffi-bindgen generate \
        --library target/debug/libtrackrecord_sensor.so \
        --language swift \
        --out-dir bindings/swift

# Generate all bindings
bindings: bindings-kotlin bindings-swift

# Clean build artifacts
clean:
    cargo clean
    rm -rf bindings/

# Run all checks (CI)
ci: fmt-check lint test

# Build for Android (requires NDK)
android-build target="aarch64-linux-android":
    cargo build --target {{target}} --release

# Build for iOS (requires Xcode)
ios-build:
    cargo build --target aarch64-apple-ios --release

# Show library size
size: release
    ls -lh target/release/libtrackrecord_sensor.so 2>/dev/null || ls -lh target/release/libtrackrecord_sensor.a 2>/dev/null || echo "Library not found"

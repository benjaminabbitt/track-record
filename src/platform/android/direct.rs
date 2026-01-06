//! Android direct channel support for lowest latency.
//!
//! Uses AHardwareBuffer for zero-copy sensor data access.

// TODO: Implement direct channel support
// This requires:
// - AHardwareBuffer allocation
// - ASensorManager_createSharedMemoryDirectChannel
// - Polling the hardware buffer for samples

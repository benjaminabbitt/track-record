//! iOS version detection.

/// Get iOS version as (major, minor, patch)
pub fn ios_version() -> (u64, u64, u64) {
    // TODO: Use objc2-foundation NSProcessInfo
    // let info = NSProcessInfo::processInfo();
    // let version = info.operatingSystemVersion();
    // (version.majorVersion as u64, version.minorVersion as u64, version.patchVersion as u64)

    // Placeholder - will be replaced with actual implementation
    (17, 0, 0)
}

/// Check if iOS version supports a feature
pub fn supports_version(major: u64, minor: u64) -> bool {
    let (cur_major, cur_minor, _) = ios_version();
    cur_major > major || (cur_major == major && cur_minor >= minor)
}

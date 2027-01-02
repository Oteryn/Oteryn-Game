//! The player's local time for the console: OTClient stamps each line with `os.date`.

/// Seconds of the local clock since the Unix epoch.
pub(in crate::play) fn local_seconds() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    localized(now).unwrap_or(now)
}

#[cfg(windows)]
#[allow(unsafe_code)] // One call over two owned stack values.
fn localized(seconds: u64) -> Option<u64> {
    use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime};
    /// Seconds from 1601, the FILETIME epoch, to 1970.
    const EPOCH: u64 = 11_644_473_600;
    let ticks = seconds.checked_add(EPOCH)?.checked_mul(10_000_000)?;
    let utc = FILETIME {
        dwLowDateTime: (ticks & 0xffff_ffff) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: both pointers are to live, properly aligned FILETIME values of this frame.
    if unsafe { FileTimeToLocalFileTime(&raw const utc, &raw mut local) } == 0 {
        return None;
    }
    let ticks = (u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime);
    (ticks / 10_000_000).checked_sub(EPOCH)
}

/// Only the Windows client is shipped; elsewhere the console shows UTC.
#[cfg(not(windows))]
fn localized(_seconds: u64) -> Option<u64> {
    None
}

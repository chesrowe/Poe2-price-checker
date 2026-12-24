//! How much memory the PC can still give out. Each of the long search's
//! helpers holds about 1 GB, for days, beside a game that takes 15.

/// Megabytes a program could still be given (none: can't be told).
///
/// On Windows that's what is left of the commit limit (memory and page
/// file), not free RAM: it's what an allocation is refused by, and it runs
/// out while RAM still looks free.
#[cfg(windows)]
pub fn left_mb() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: a valid, writable MEMORYSTATUSEX with its length set, as the
    // call asks; it keeps no pointer to it.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
    Some(status.ullAvailPageFile >> 20)
}

#[cfg(not(windows))]
pub fn left_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    line.split_whitespace()
        .nth(1)?
        .parse::<u64>()
        .ok()
        .map(|kb| kb >> 10)
}

#[cfg(test)]
mod tests {
    /// It can be told on the systems the app is built and tested on.
    #[test]
    fn memory_left_is_told() {
        assert!(super::left_mb().is_some_and(|mb| mb > 0));
    }
}

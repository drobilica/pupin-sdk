//! Sockets handed over by systemd socket activation, by their `FileDescriptorName`.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};

static TAKEN: AtomicBool = AtomicBool::new(false);

/// The handed-over sockets; only the first call gets them, later calls get none.
pub fn listen_fds() -> Vec<(String, OwnedFd)> {
    if TAKEN.swap(true, Ordering::SeqCst) {
        return Vec::new();
    }
    let mine = std::env::var("LISTEN_PID").ok().and_then(|p| p.parse::<u32>().ok()) == Some(std::process::id());
    let count: i32 = std::env::var("LISTEN_FDS").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    if !mine || count <= 0 {
        return Vec::new();
    }
    let names: Vec<String> = std::env::var("LISTEN_FDNAMES").unwrap_or_default().split(':').map(String::from).collect();
    (0..count)
        .map(|i| {
            // SAFETY: systemd hands us fds 3..3+count, nothing else in the process owns them, and
            // TAKEN makes sure this runs once.
            let fd = unsafe { OwnedFd::from_raw_fd(3 + i) };
            // SAFETY: setting close-on-exec on a descriptor we own.
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
            (names.get(i as usize).cloned().unwrap_or_default(), fd)
        })
        .collect()
}

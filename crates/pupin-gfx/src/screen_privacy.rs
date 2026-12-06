//! Coordinates the local pairing display with the framebuffer reader.

use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

const DEVICE_DIR: &str = "/run/pupin-megalink-privacy";

fn directory() -> PathBuf {
    crate::virtual_device::dir().unwrap_or_else(|| DEVICE_DIR.into())
}

pub struct Guard {
    _lock: File,
    marker: PathBuf,
}

impl Guard {
    pub fn hide() -> io::Result<Self> {
        let dir = directory();
        let lock = File::open(dir.join("screen.lock"))?;
        flock(&lock, libc::LOCK_EX | libc::LOCK_NB)?;
        let marker = dir.join("hidden");
        fs::write(&marker, [])?;
        Ok(Self {
            _lock: lock,
            marker,
        })
    }

    pub fn reveal(self) -> io::Result<()> {
        remove_marker(self.marker)
    }
}

fn flock(file: &File, operation: i32) -> io::Result<()> {
    // SAFETY: flock borrows a live file descriptor.
    if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn remove_marker(path: PathBuf) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Call only after drawing a frame without private information.
pub fn clear_after_present() -> io::Result<()> {
    let dir = directory();
    let lock = File::open(dir.join("screen.lock"))?;
    flock(&lock, libc::LOCK_EX | libc::LOCK_NB)?;
    remove_marker(dir.join("hidden"))
}

pub fn read_guard() -> io::Result<File> {
    let dir = directory();
    let lock = File::open(dir.join("screen.lock"))?;
    flock(&lock, libc::LOCK_SH | libc::LOCK_NB)?;
    match fs::symlink_metadata(dir.join("hidden")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(lock),
        _ => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private screen",
        )),
    }
}

pub fn available() -> bool {
    directory().join("screen.lock").is_file()
}

pub fn held() -> bool {
    let dir = directory();
    if !dir.join("hidden").is_file() {
        return false;
    }
    File::open(dir.join("screen.lock")).is_ok_and(|lock| {
        flock(&lock, libc::LOCK_SH | libc::LOCK_NB)
            .is_err_and(|err| err.kind() == io::ErrorKind::WouldBlock)
    })
}

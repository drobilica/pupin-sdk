//! Who may talk to engines: root, the device user (the device UI), megaLink's service user and
//! the host's own user.

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// The device's own user, who runs the home screen and apps; its control always wins.
pub const DEVICE_UID: u32 = 1000;

pub fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of the size we pass on a socket we own.
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) };
    (r == 0).then_some(cred.uid)
}

pub fn uid_of(user: &std::ffi::CStr) -> Option<u32> {
    // SAFETY: a zeroed passwd is a valid out-parameter for getpwnam_r.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 1024];
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: getpwnam_r writes into pw and buf, both sized as passed, and sets out on success.
    let r = unsafe { libc::getpwnam_r(user.as_ptr(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut out) };
    (r == 0 && !out.is_null()).then_some(pw.pw_uid)
}

/// The users allowed in, looked up once.
pub struct Allowed {
    own: u32,
    megalink: Option<u32>,
}

impl Allowed {
    pub fn look_up() -> Allowed {
        // SAFETY: getuid cannot fail.
        Allowed { own: unsafe { libc::getuid() }, megalink: uid_of(c"megalink") }
    }

    pub fn contains(&self, uid: u32) -> bool {
        uid == 0 || uid == self.own || uid == DEVICE_UID || Some(uid) == self.megalink
    }
}

//! Screen text for megaLink. The home screen hands an app it starts one end of a socket pair
//! (`PUPINUI_TEXT_FD=<fd>,<home screen pid>`) and asks over it for the text on the app's screen
//! when a client wants it; the app answers only when asked, so nothing runs while nobody looks.
//!
//! On the wire, one datagram each way: an ask is `T` + nonce (u32 LE); the answer is `T` +
//! nonce + seq (u64 LE) + the text in UTF-8. Other tags are ignored.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The variable that tells an app which fd to answer on.
pub const ENV: &str = "PUPINUI_TEXT_FD";
const ASK: u8 = b'T';
const HEAD: usize = 1 + 4 + 8;

/// The app's end: answers asks with the text of what it last presented.
pub struct ScreenText {
    sock: Option<OwnedFd>,
    seq: u64,
}

impl ScreenText {
    /// From `$PUPINUI_TEXT_FD`; inert when the app was not started that way, for the app's own
    /// children (the variable names their parent's parent) and after the first call.
    pub fn from_env() -> ScreenText {
        static TAKEN: AtomicBool = AtomicBool::new(false);
        let ours = std::env::var(ENV).ok().and_then(|v| handed_to_us(&v)).filter(|fd| is_socket(*fd));
        let fd = ours.filter(|_| !TAKEN.swap(true, Ordering::SeqCst));
        // SAFETY: our parent, the home screen, passed this fd to this process, and only this
        // first call takes it.
        ScreenText::on(fd.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    fn on(sock: Option<OwnedFd>) -> ScreenText {
        let sock = sock.filter(|s| set_flags(s.as_raw_fd()).is_ok());
        ScreenText { sock, seq: 0 }
    }

    /// For the app's poll: readable when someone asks.
    pub fn fd(&self) -> Option<RawFd> {
        self.sock.as_ref().map(|s| s.as_raw_fd())
    }

    /// The screen changed; call after each present.
    pub fn presented(&mut self) {
        self.seq += 1;
    }

    /// Answers every ask waiting; `text` runs at most once, and only when someone asked. Call it
    /// after drawing, so the text matches the keys already handled.
    pub fn answer(&mut self, text: impl FnOnce() -> String) {
        let Some(sock) = &self.sock else { return };
        let mut nonces = Vec::new();
        let mut buf = [0u8; 16];
        loop {
            // SAFETY: a non-blocking read of one datagram into our buffer.
            let n = unsafe { libc::recv(sock.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
            match n {
                0 => {
                    self.sock = None;
                    return;
                }
                n if n < 0 => break,
                n if n >= 5 && buf[0] == ASK => nonces.push([buf[1], buf[2], buf[3], buf[4]]),
                _ => {}
            }
        }
        if nonces.is_empty() {
            return;
        }
        let text = text();
        for nonce in nonces {
            let mut reply = Vec::with_capacity(HEAD + text.len());
            reply.push(ASK);
            reply.extend(nonce);
            reply.extend(self.seq.to_le_bytes());
            reply.extend(text.as_bytes());
            match send(sock, &reply, libc::MSG_DONTWAIT) {
                Ok(()) => {}
                Err(e) if gone(&e) => {
                    self.sock = None;
                    return;
                }
                Err(_) => return,
            }
        }
    }
}

/// The home screen's end: asks the app and waits for its answer.
pub struct Asker {
    sock: Option<OwnedFd>,
    nonce: u32,
}

/// A new pair: the asker, and the end to hand the app (close-on-exec; clear that for the child).
pub fn pair() -> io::Result<(Asker, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: socketpair fills both fds on success; we take ownership of each below.
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both fds were just created and nothing else owns them.
    let (ours, theirs) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    Ok((Asker { sock: Some(ours), nonce: 0 }, theirs))
}

impl Asker {
    /// The text and its sequence number, or `None` when the app did not answer in time or has
    /// gone; once gone, it is not asked again.
    pub fn ask(&mut self, timeout: Duration) -> Option<(u64, String)> {
        let sock = self.sock.as_ref()?;
        self.nonce = self.nonce.wrapping_add(1);
        let mut ask = vec![ASK];
        ask.extend(self.nonce.to_le_bytes());
        match send(sock, &ask, libc::MSG_DONTWAIT) {
            Ok(()) => {}
            Err(e) if gone(&e) => {
                self.sock = None;
                return None;
            }
            Err(_) => return None,
        }
        let until = Instant::now() + timeout;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut pfd = libc::pollfd { fd: sock.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: polling our own socket for at most `left`.
            match unsafe { libc::poll(&mut pfd, 1, left.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32) } {
                0 => return None,
                n if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
                n if n < 0 => return None,
                _ => {}
            }
            // SAFETY: reading one datagram into our buffer.
            let n = unsafe { libc::recv(sock.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), libc::MSG_DONTWAIT) };
            if n == 0 {
                self.sock = None;
                return None;
            }
            let Ok(n) = usize::try_from(n) else { continue };
            let reply = &buf[..n];
            if n >= HEAD && reply[0] == ASK && reply[1..5] == self.nonce.to_le_bytes() {
                let seq = u64::from_le_bytes(reply[5..HEAD].try_into().ok()?);
                return Some((seq, String::from_utf8_lossy(&reply[HEAD..]).into_owned()));
            }
        }
    }
}

/// One datagram, never waiting: a peer that does not read must not stall the sender.
fn send(sock: &OwnedFd, data: &[u8], flags: i32) -> io::Result<()> {
    // SAFETY: sending our buffer as one datagram; MSG_NOSIGNAL turns a gone peer into an error.
    if unsafe { libc::send(sock.as_raw_fd(), data.as_ptr().cast(), data.len(), flags | libc::MSG_NOSIGNAL) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The other end has closed, rather than being busy or the text too big this time.
fn gone(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EPIPE | libc::ECONNRESET | libc::ENOTCONN))
}

/// The variable's value for a child of the home screen: `<fd>,<home screen pid>`.
pub fn env_value(fd: RawFd) -> String {
    format!("{fd},{}", std::process::id())
}

/// The fd, when the value was written by our own parent.
fn handed_to_us(value: &str) -> Option<RawFd> {
    let (fd, parent) = value.split_once(',')?;
    // SAFETY: getppid cannot fail.
    (parent.parse::<i32>().ok()? == unsafe { libc::getppid() }).then(|| fd.parse().ok()).flatten()
}

fn is_socket(fd: RawFd) -> bool {
    // SAFETY: fstat on a number that may not be an fd only fails; it fills our struct.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    unsafe { libc::fstat(fd, &mut st) == 0 && st.st_mode & libc::S_IFMT == libc::S_IFSOCK }
}

fn set_flags(fd: RawFd) -> io::Result<()> {
    // SAFETY: reading and setting the flags of an fd we own.
    let ok = unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        fl >= 0 && libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK) == 0 && libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == 0
    };
    if ok { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// An app on its own thread that answers once asked; it reports each time it built text.
    fn app(theirs: OwnedFd, presents: u64) -> mpsc::Receiver<()> {
        let (built, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut st = ScreenText::on(Some(theirs));
            (0..presents).for_each(|_| st.presented());
            while let Some(fd) = st.fd() {
                let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                // SAFETY: polling the test's socket.
                unsafe { libc::poll(&mut pfd, 1, 2000) };
                st.answer(|| {
                    let _ = built.send(());
                    "Hello\n>Item 2".into()
                });
            }
        });
        rx
    }

    #[test]
    fn the_app_answers_with_its_text_and_seq_only_when_asked() {
        let (mut asker, theirs) = pair().unwrap();
        let built = app(theirs, 3);
        std::thread::sleep(Duration::from_millis(50));
        assert!(built.try_recv().is_err(), "no text built while nobody asks");
        assert_eq!(asker.ask(Duration::from_secs(1)), Some((3, "Hello\n>Item 2".to_string())));
        assert!(built.try_recv().is_ok());
        drop(asker);
    }

    #[test]
    fn a_silent_app_times_out_and_a_late_answer_is_dropped() {
        let (mut asker, theirs) = pair().unwrap();
        let mut st = ScreenText::on(Some(theirs));
        let t0 = Instant::now();
        assert_eq!(asker.ask(Duration::from_millis(100)), None);
        assert!(t0.elapsed() >= Duration::from_millis(100));
        st.answer(|| "late".into());
        let fresh = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            st.presented();
            st.answer(|| "fresh".into());
            st
        });
        assert_eq!(asker.ask(Duration::from_secs(1)), Some((1, "fresh".to_string())), "the old nonce's answer is skipped");
        let mut st = fresh.join().unwrap();
        drop(asker);
        st.answer(|| unreachable!());
        assert_eq!(st.fd(), None, "the home screen is gone: the app stops listening");
    }

    #[test]
    fn an_app_that_never_reads_cannot_stall_the_home_screen() {
        let (mut asker, _theirs) = pair().unwrap();
        let t0 = Instant::now();
        for _ in 0..1000 {
            assert_eq!(asker.ask(Duration::ZERO), None);
        }
        assert!(t0.elapsed() < Duration::from_secs(5) && asker.sock.is_some(), "a full queue is no answer, not gone");
    }

    #[test]
    fn only_a_child_of_the_home_screen_takes_the_fd() {
        // SAFETY: getppid cannot fail.
        let parent = unsafe { libc::getppid() };
        assert_eq!(handed_to_us(&format!("7,{parent}")), Some(7));
        assert_eq!(handed_to_us(&format!("7,{}", parent + 1)), None, "a grandchild sees its grandparent's pid");
        assert_eq!(handed_to_us("7"), None);
    }

    #[test]
    fn a_gone_app_is_not_asked_again_and_no_fd_is_inert() {
        let (mut asker, theirs) = pair().unwrap();
        drop(theirs);
        assert_eq!(asker.ask(Duration::from_secs(1)), None);
        assert!(asker.sock.is_none());
        let mut none = ScreenText::on(None);
        none.answer(|| unreachable!());
        assert_eq!(none.fd(), None);
    }
}

use megalink_server::{Keyboard, LocalTcp, Screen, Server};
use std::ffi::{CStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const USAGE: &str =
    "usage: megalink-sim (--ui PATH | --build-ui CHECKOUT) [--apps DIR] [--port PORT]";

struct Options {
    ui: PathBuf,
    apps: Option<PathBuf>,
    port: u16,
}

fn options(mut args: impl Iterator<Item = OsString>) -> io::Result<Options> {
    let mut ui = None;
    let mut apps = None;
    let mut port = 0;
    while let Some(flag) = args.next() {
        let argument = args.next().ok_or_else(|| io::Error::other(USAGE))?;
        match flag.to_str() {
            Some("--ui") => ui = Some(fs::canonicalize(argument)?),
            Some("--apps") => apps = Some(fs::canonicalize(argument)?),
            Some("--port") => {
                port = argument
                    .to_str()
                    .and_then(|arg| arg.parse().ok())
                    .ok_or_else(|| io::Error::other("port must be a number from 0 to 65535"))?;
            }
            _ => return Err(io::Error::other(USAGE)),
        }
    }
    let ui = ui.ok_or_else(|| io::Error::other(USAGE))?;
    Ok(Options { ui, apps, port })
}

struct RunDir(PathBuf);

impl RunDir {
    fn new() -> io::Result<Self> {
        let mut name = *b"/tmp/megalink-sim.XXXXXX\0";
        // SAFETY: name is a mutable NUL-terminated template and mkdtemp writes in place.
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        let path = CStr::from_bytes_until_nul(&name).map_err(io::Error::other)?;
        let dir = Self(std::ffi::OsStr::from_bytes(path.to_bytes()).into());
        for subdir in ["keys", "engines", "apps", "config", "home"] {
            fs::create_dir(dir.0.join(subdir))?;
        }
        Ok(dir)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Ui(Child);

impl Ui {
    fn start(opts: &Options, dir: &Path) -> io::Result<Self> {
        let mut command = Command::new(&opts.ui);
        command
            .arg("device")
            .env(pupin_gfx::virtual_device::ENV, dir)
            .env("PUPIN_ENGINE_DIR", dir.join("engines"))
            .env(
                "PUPINUI_APP_DIRS",
                opts.apps.clone().unwrap_or_else(|| dir.join("apps")),
            )
            .env("PUPINUI_RUNTIME", dir.join("ui"))
            .env("PUPINUI_CONFIG", dir.join("config"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_DATA_HOME", dir.join("config"))
            .env("HOME", dir.join("home"))
            .env("PUPIN_THEME", "Console")
            .stdin(std::process::Stdio::null());
        // SAFETY: only signal-mask calls between fork and exec.
        unsafe {
            command.pre_exec(|| {
                let mut mask = std::mem::zeroed();
                libc::sigemptyset(&mut mask);
                let result = libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
                if result != 0 {
                    return Err(io::Error::from_raw_os_error(result));
                }
                Ok(())
            });
        }
        let mut ui = Self(command.spawn()?);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dir.join("ui/ready").is_file() {
            if let Some(status) = ui.0.try_wait()? {
                return Err(io::Error::other(format!("pupinUI exited with {status}")));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "pupinUI did not become ready",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(ui)
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        // SAFETY: the child has not been reaped, so the pid still identifies it.
        unsafe {
            libc::kill(self.0.id() as i32, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if self.0.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct VirtualScreen {
    path: PathBuf,
    watch: OwnedFd,
}

impl VirtualScreen {
    fn open(dir: &Path) -> io::Result<Self> {
        let cdir = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
        // SAFETY: requests a fresh descriptor and registers a NUL-terminated path.
        let watch = unsafe {
            let raw = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            let watch = OwnedFd::from_raw_fd(raw);
            if libc::inotify_add_watch(raw, cdir.as_ptr(), libc::IN_MOVED_TO) < 0 {
                return Err(io::Error::last_os_error());
            }
            watch
        };
        Ok(Self {
            path: dir.join("frame.rgb565"),
            watch,
        })
    }
}

impl Screen for VirtualScreen {
    fn read(&mut self, frame: &mut [u8]) -> io::Result<()> {
        File::open(&self.path)?.read_exact(frame)
    }

    fn inotify_fd(&self) -> Option<RawFd> {
        Some(self.watch.as_raw_fd())
    }

    fn drain(&mut self) -> bool {
        let mut buffer = [0u8; 4096];
        let mut updated = false;
        loop {
            // SAFETY: the descriptor and buffer are valid for this read.
            if unsafe {
                libc::read(
                    self.watch.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            } <= 0
            {
                return updated;
            }
            updated = true;
        }
    }
}

struct VirtualKeyboard {
    dir: PathBuf,
    socket: UnixDatagram,
}

impl VirtualKeyboard {
    fn open(dir: &Path) -> io::Result<Self> {
        let socket = UnixDatagram::unbound()?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            dir: dir.join("keys"),
            socket,
        })
    }
}

impl Keyboard for VirtualKeyboard {
    fn set(&mut self, code: u16, down: bool) -> io::Result<()> {
        let mut event = [0; 24];
        event[16..18].copy_from_slice(&1u16.to_le_bytes());
        event[18..20].copy_from_slice(&code.to_le_bytes());
        event[20..24].copy_from_slice(&i32::from(down).to_le_bytes());
        let mut sent = false;
        for entry in fs::read_dir(&self.dir)?.flatten() {
            match self.socket.send_to(&event, entry.path()) {
                Ok(_) => sent = true,
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    let _ = fs::remove_file(entry.path());
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        if sent {
            Ok(())
        } else {
            Err(io::Error::other("no simulated keyboard reader"))
        }
    }
}

fn signals() -> io::Result<OwnedFd> {
    // SAFETY: the mask lives through the system calls; signalfd returns a new descriptor.
    unsafe {
        let mut mask = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGCHLD] {
            libc::sigaddset(&mut mask, signal);
        }
        let result = libc::pthread_sigmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut());
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        let fd = libc::signalfd(-1, &mask, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

pub fn run(args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let options = options(args)?;
    let signals = signals()?;
    let dir = RunDir::new()?;
    let _engines = crate::fixtures::Engines::start(&dir.0.join("engines"))?;
    let listener = LocalTcp::bind(options.port)?;
    let address = listener.local_addr()?;
    let token = megalink_client::local::TokenFile::create(address)?;
    let listener = listener.authenticate(token.bytes());
    let screen = VirtualScreen::open(&dir.0)?;
    let keyboard = VirtualKeyboard::open(&dir.0)?;
    let mut ui = Ui::start(&options, &dir.0)?;
    let shell = SocketAddr::from_pathname(dir.0.join("control.sock"))?;
    let mut server = Server::new(
        screen,
        keyboard,
        shell,
        &dir.0.join("engines"),
        "pupin simulator".into(),
    );
    server.listen(listener);
    println!("{address}");
    server.run(Some(signals.as_raw_fd()))?;
    if let Some(status) = ui.0.try_wait()? {
        return Err(io::Error::other(format!("pupinUI exited with {status}")));
    }
    Ok(())
}

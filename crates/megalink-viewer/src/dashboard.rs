use crate::{
    Options, SessionEnd, layout, run,
    status::{State, Status},
};
use minifb::{
    InputCallback, Key, KeyRepeat, MouseButton, MouseMode, ScaleMode, Window, WindowOptions,
};
use pupin_gfx::{Canvas, Rgb, font::fonts};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const WIDTH: usize = 320;
const HEIGHT: usize = 170;
const MENU_SCALE: usize = 2;
pub const WINDOW_WIDTH: usize = WIDTH * MENU_SCALE;
pub const WINDOW_HEIGHT: usize = HEIGHT * MENU_SCALE;

fn menu_position((x, y): (f32, f32)) -> (f32, f32) {
    (x / MENU_SCALE as f32, y / MENU_SCALE as f32)
}

fn paint_menu_pixels(target: &mut [u32], stride: usize, canvas: &Canvas) {
    for (y, row) in target.chunks_exact_mut(stride).enumerate() {
        let row = &mut row[..WINDOW_WIDTH];
        let source_y = y / MENU_SCALE;
        for (x, pair) in row.as_chunks_mut::<MENU_SCALE>().0.iter_mut().enumerate() {
            pair.fill(layout::rgb565(canvas.px[source_y * WIDTH + x]));
        }
    }
}
const BG: Rgb = Rgb::hex(0x111820);
const PANEL: Rgb = Rgb::hex(0x253747);
const INK: Rgb = Rgb::hex(0xecf5fa);
const MUTED: Rgb = Rgb::hex(0x91a9b9);
const GREEN: Rgb = Rgb::hex(0x7ae1ab);

#[derive(Clone, Default)]
struct Device {
    wifi: String,
    usb: String,
    bluetooth: String,
}

impl Device {
    fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|dir| Path::new(&dir).join(".config")))
            .map(|dir| dir.join("megalink-viewer/device"))
    }

    fn load() -> Self {
        let config = Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        let mut lines = config.lines();
        Self {
            wifi: lines.next().unwrap_or_default().into(),
            usb: lines.next().unwrap_or_default().into(),
            bluetooth: lines.next().unwrap_or_default().into(),
        }
    }

    fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("No configuration directory")?;
        std::fs::create_dir_all(path.parent().ok_or("Invalid device settings path")?)
            .and_then(|()| {
                std::fs::write(
                    path,
                    format!("{}\n{}\n{}\n", self.wifi, self.usb, self.bluetooth),
                )
            })
            .map_err(|error| format!("Saving device settings: {error}"))
    }

    fn status(&self) -> Status {
        Status::read(
            nonempty(&self.usb),
            nonempty(&self.wifi),
            nonempty(&self.bluetooth),
        )
    }
}

fn nonempty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

pub fn print_status(args: impl Iterator<Item = String>) -> Result<(), String> {
    const HELP: &str =
        "usage: pupin device status [--wifi HOST:PORT] [-s ADB_SERIAL] [--bluetooth MAC]";
    let mut device = Device::load();
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--wifi" => device.wifi = args.next().ok_or(HELP)?,
            "-s" => device.usb = args.next().ok_or(HELP)?,
            "--bluetooth" => device.bluetooth = args.next().ok_or(HELP)?,
            _ => return Err(HELP.into()),
        }
    }
    let status = device.status();
    for (name, state) in status.entries() {
        let suffix = if name == "BT" {
            " (megaLink unavailable)"
        } else {
            ""
        };
        println!("{name}: {}{suffix}", state.label());
    }
    if let Some(serial) = &status.usb_serial {
        println!("USB serial: {serial}");
    }
    if status.bluetooth_paired {
        println!("Bluetooth peer paired");
    }
    println!(
        "BLE wake: {}",
        if status.wake_advertised() {
            "Advertised"
        } else {
            "Unknown"
        }
    );
    Ok(())
}

struct Simulator(Child);
type Launch = Result<(Options, Option<Simulator>, bool), String>;

impl Simulator {
    fn start(source: &SimulatorSource, cancel: &AtomicBool) -> Result<(Self, String), String> {
        let mut sim = Self(
            Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .args(["--simulator-child", source.flag()])
                .arg(source.path())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0)
                .spawn()
                .map_err(|error| format!("Starting simulator: {error}"))?,
        );
        let mut errors = sim
            .0
            .stderr
            .take()
            .ok_or("No simulator diagnostics output")?;
        let diagnostics = worker(move || {
            let mut text = String::new();
            let _ = errors.read_to_string(&mut text);
            text
        });
        let mut address = String::new();
        let output = sim.0.stdout.take().ok_or("No simulator readiness output")?;
        let mut fd = libc::pollfd {
            fd: output.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            if cancel.load(Ordering::Relaxed) {
                // SAFETY: the unreaped child owns this process group.
                unsafe {
                    libc::kill(-(sim.0.id() as i32), libc::SIGTERM);
                }
                return Err("Simulator launch cancelled".into());
            }
            // SAFETY: fd refers to the open stdout pipe for the simulator.
            match unsafe { libc::poll(&mut fd, 1, 100) } {
                0 => {}
                n if n > 0 => break,
                _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
                _ => {
                    return Err(format!(
                        "Waiting for simulator: {}",
                        std::io::Error::last_os_error()
                    ));
                }
            }
        }
        BufReader::new(output)
            .read_line(&mut address)
            .map_err(|error| error.to_string())?;
        let endpoint = address
            .trim()
            .parse::<std::net::SocketAddr>()
            .ok()
            .filter(|endpoint| endpoint.ip().is_loopback())
            .ok_or_else(|| {
                let output = diagnostics
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap_or_default();
                if output.trim().is_empty() {
                    "Simulator exited before reporting a loopback address".into()
                } else {
                    output
                }
            })?;
        Ok((sim, endpoint.to_string()))
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        // SAFETY: the child has not been reaped and its PID still identifies it.
        unsafe {
            libc::kill(self.0.id() as i32, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct TextInput(Rc<RefCell<String>>);

impl InputCallback for TextInput {
    fn add_char(&mut self, code: u32) {
        if let Some(ch) = char::from_u32(code).filter(|ch| !ch.is_control()) {
            self.0.borrow_mut().push(ch);
        }
    }

    fn set_key_state(&mut self, _: Key, _: bool) {}
}

#[derive(Clone, Copy)]
enum Action {
    Simulator,
    Wifi,
    Ble,
    Usb,
}

enum Page {
    Home,
    Connect,
    Checkout(String),
    Diagnostics {
        lines: Vec<String>,
        offset: usize,
        reconnect: bool,
    },
}

enum Poll<T> {
    Pending,
    Ready(T),
}

fn poll<T>(job: &mpsc::Receiver<T>) -> Option<Poll<T>> {
    match job.try_recv() {
        Ok(result) => Some(Poll::Ready(result)),
        Err(mpsc::TryRecvError::Empty) => Some(Poll::Pending),
        Err(mpsc::TryRecvError::Disconnected) => None,
    }
}

fn worker<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(run());
    });
    receiver
}

fn diagnostics(error: String, reconnect: bool) -> Page {
    eprintln!("{error}");
    let mut lines = Vec::new();
    for line in error.lines() {
        let chars: Vec<_> = line.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for chunk in chars.chunks(37) {
            lines.push(chunk.iter().collect());
        }
    }
    Page::Diagnostics {
        lines,
        offset: 0,
        reconnect,
    }
}

fn text(canvas: &mut Canvas, x: i32, y: i32, value: &str, ink: Rgb) {
    fonts().s.draw(canvas, x, y, value, ink);
}

fn button(canvas: &mut Canvas, x: i32, y: i32, width: i32, label: &str) {
    canvas.fill(x, y, width, 25, PANEL);
    text(canvas, x + 8, y + 4, label, INK);
}

fn draw_status(canvas: &mut Canvas, status: &Status) {
    for (index, (label, state)) in status.entries().into_iter().enumerate() {
        let x = 10 + index as i32 * 77;
        let color = match state {
            State::Connected | State::Active => GREEN,
            State::Available => INK,
            _ => MUTED,
        };
        canvas.fill(x, 10, 6, 6, color);
        text(canvas, x + 11, 4, label, color);
    }
}

pub struct SessionStatus {
    device: Device,
    pub simulator: bool,
    pub builds_ui: bool,
    transport: Action,
    last: Status,
    tick: Instant,
    pending: Option<mpsc::Receiver<Status>>,
    saved: bool,
}

impl SessionStatus {
    fn new(device: Device, simulator: bool, builds_ui: bool, transport: Action) -> Self {
        Self {
            device,
            simulator,
            builds_ui,
            transport,
            last: Status::default(),
            tick: Instant::now(),
            pending: None,
            saved: false,
        }
    }

    pub fn paint(
        &mut self,
        bar: &mut Canvas,
        connected: bool,
        access: Option<&str>,
        waiting: Option<&str>,
    ) {
        bar.clear(BG);
        button(bar, 6, 2, 49, "Back");
        if self.simulator {
            text(bar, 66, 6, "Local simulator", GREEN);
            let action = if self.builds_ui { "Rebuild" } else { "Restart" };
            button(bar, 235, 2, 79, action);
        } else {
            if connected && !self.saved {
                self.saved = true;
                if let Err(error) = self.device.save() {
                    eprintln!("{error}");
                }
            }
            if let Some(job) = &self.pending {
                match poll(job) {
                    Some(Poll::Pending) => {}
                    Some(Poll::Ready(status)) => {
                        self.last = status;
                        self.pending = None;
                    }
                    None => self.pending = None,
                }
            } else if Instant::now() >= self.tick {
                let device = self.device.clone();
                self.pending = Some(worker(move || device.status()));
                self.tick = Instant::now() + Duration::from_secs(7);
            }
            if connected {
                if matches!(self.transport, Action::Ble) {
                    self.last.ble = State::Active;
                } else if matches!(self.transport, Action::Wifi) {
                    self.last.wifi = State::Active;
                } else if matches!(self.last.usb, State::Connected | State::Active) {
                    self.last.usb = State::Active;
                }
            }
            for (index, (label, state)) in self.last.entries().into_iter().enumerate() {
                let x = 66 + index as i32 * 62;
                let color = match state {
                    State::Connected | State::Active => GREEN,
                    State::Available => INK,
                    _ => MUTED,
                };
                bar.fill(x, 10, 6, 6, color);
                text(bar, x + 10, 4, label, color);
            }
            let active = match self.transport {
                Action::Wifi => "Wi-Fi",
                Action::Ble => "BLE",
                Action::Usb => "USB",
                Action::Simulator => "Simulator",
            };
            let message = if connected {
                format!("{active} in use / {}", access.unwrap_or("Unreported"))
            } else {
                format!("Connecting via {active}")
            };
            let wake_seen = self.last.wake_advertised();
            text(
                bar,
                10,
                45,
                if wake_seen {
                    "BLE wake advertised"
                } else {
                    "BLE wake unknown"
                },
                if wake_seen { GREEN } else { MUTED },
            );
            text(bar, 10, 29, waiting.unwrap_or(&message), INK);
        }
    }

    pub fn height(&self) -> usize {
        if self.simulator { 29 } else { 63 }
    }

    pub fn back_at(position: (f32, f32)) -> bool {
        let (x, y) = menu_position(position);
        (6.0..55.0).contains(&x) && (2.0..27.0).contains(&y)
    }

    pub fn restart_at(position: (f32, f32)) -> bool {
        let (x, y) = menu_position(position);
        (235.0..314.0).contains(&x) && (2.0..27.0).contains(&y)
    }
}

pub struct SessionSurface {
    pub pixels: Vec<u32>,
    pub window_size: (usize, usize),
    bar: Canvas,
    source: (usize, usize),
    origin: (usize, usize),
    size: (usize, usize),
    header_height: usize,
}

impl SessionSurface {
    pub fn new(
        width: usize,
        height: usize,
        header: Option<&SessionStatus>,
        available: (usize, usize),
    ) -> Self {
        let header_height = header.map_or(0, |header| header.height() * MENU_SCALE);
        let (window_size, size) = if header.is_some_and(|header| header.simulator) {
            let space = WINDOW_HEIGHT - header_height;
            let size = if WINDOW_WIDTH * height <= space * width {
                (WINDOW_WIDTH, (WINDOW_WIDTH * height / width).max(1))
            } else {
                ((space * width / height).max(1), space)
            };
            ((WINDOW_WIDTH, WINDOW_HEIGHT), size)
        } else {
            let scale = (available.0 / width)
                .min(available.1.saturating_sub(header_height) / height)
                .clamp(1, 2);
            let size = (width * scale, height * scale);
            let w = if header.is_some() {
                size.0.max(WINDOW_WIDTH)
            } else {
                size.0
            };
            ((w, size.1 + header_height), size)
        };
        Self {
            pixels: vec![layout::rgb565(BG.to565()); window_size.0 * window_size.1],
            bar: Canvas::new(),
            window_size,
            source: (width, height),
            origin: (
                (window_size.0 - size.0) / 2,
                (window_size.1 - size.1 + header_height) / 2,
            ),
            size,
            header_height,
        }
    }

    pub fn paint(
        &mut self,
        header: Option<&mut SessionStatus>,
        source: &[u32],
        connected: bool,
        access: Option<&str>,
        waiting: Option<&str>,
    ) {
        let stride = self.window_size.0;
        if let Some(header) = header {
            header.paint(&mut self.bar, connected, access, waiting);
            paint_menu_pixels(
                &mut self.pixels[..self.header_height * stride],
                stride,
                &self.bar,
            );
        }
        let ((x, y), (w, h), (source_width, source_height)) = (self.origin, self.size, self.source);
        for row in 0..h {
            let start = (y + row) * stride + x;
            let source_start = row * source_height / h * source_width;
            for column in 0..w {
                self.pixels[start + column] = source[source_start + column * source_width / w];
            }
        }
    }

    pub fn content_position(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (left, top) = self.origin;
        let (w, h) = self.size;
        let (x, y) = (x - left as f32, y - top as f32);
        ((0.0..w as f32).contains(&x) && (0.0..h as f32).contains(&y)).then(|| {
            (
                x * self.source.0 as f32 / w as f32,
                y * self.source.1 as f32 / h as f32,
            )
        })
    }
}

#[derive(Clone)]
enum SimulatorSource {
    Checkout(PathBuf),
    Bundled(PathBuf),
}

impl SimulatorSource {
    fn flag(&self) -> &'static str {
        match self {
            Self::Checkout(_) => "--build-ui",
            Self::Bundled(_) => "--ui",
        }
    }

    fn path(&self) -> &Path {
        match self {
            Self::Checkout(path) | Self::Bundled(path) => path,
        }
    }
}

fn checkout_config() -> Option<PathBuf> {
    Device::path().map(|path| path.with_file_name("ui-checkout"))
}

fn save_checkout(value: &str) -> Result<Option<PathBuf>, String> {
    let path = checkout_config().ok_or("No configuration directory")?;
    let value = value.trim();
    if value.is_empty() {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        return Ok(None);
    }
    let checkout = Path::new(value);
    if !checkout.is_absolute() || !checkout.join("crates/pupinui/Cargo.toml").is_file() {
        return Err("Enter the absolute path to a pupinUI checkout".into());
    }
    let directory = path.parent().ok_or("Invalid configuration path")?;
    std::fs::create_dir_all(directory)
        .and_then(|()| std::fs::write(path, value))
        .map_err(|error| format!("Saving simulator checkout: {error}"))?;
    Ok(Some(checkout.into()))
}

fn simulator_source(
    options: &Options,
    saved_checkout: Option<&Path>,
) -> Result<SimulatorSource, String> {
    if let Some(path) = options.ui_checkout.as_deref().or(saved_checkout) {
        return Ok(SimulatorSource::Checkout(path.into()));
    }
    if let Some(path) = std::env::var_os("PUPIN_WORKSPACE") {
        return Ok(SimulatorSource::Checkout(Path::new(&path).join("pupinUI")));
    }
    if let Some(binary) = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()?
                .parent()
                .map(|prefix| prefix.join("lib/pupin-desktop/pupinui"))
        })
        .filter(|path| path.is_file())
    {
        return Ok(SimulatorSource::Bundled(binary));
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .map(|root| SimulatorSource::Checkout(root.join("pupinUI")))
        .ok_or_else(|| "Select a pupinUI checkout".into())
}

fn draw(
    canvas: &mut Canvas,
    page: &Page,
    status: &Status,
    device: &Device,
    code: &str,
    field: usize,
    busy: bool,
) {
    canvas.clear(BG);
    draw_status(canvas, status);
    if busy {
        text(canvas, 10, 43, "Working...", INK);
        return;
    }
    match page {
        Page::Home => {
            fonts().m.draw(canvas, 10, 38, "CardputerZero", INK);
            button(canvas, 10, 66, 300, "Run simulator");
            button(canvas, 10, 101, 300, "Connect to CardputerZero");
            button(canvas, 10, 136, 177, "Simulator settings");
            text(
                canvas,
                10,
                20,
                if status.wake_advertised() {
                    "BLE wake advertised"
                } else {
                    "BLE wake unknown"
                },
                MUTED,
            );
        }
        Page::Connect => {
            for (index, (label, value)) in [
                ("Wi-Fi", device.wifi.as_str()),
                ("Code", code),
                ("USB", device.usb.as_str()),
                ("BLE", device.bluetooth.as_str()),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 27 + index as i32 * 20;
                canvas.fill(10, y, 300, 18, PANEL);
                let shown = if index == 1 {
                    "*".repeat(code.len())
                } else if value.is_empty() && index >= 2 {
                    "Auto".into()
                } else {
                    value
                        .chars()
                        .rev()
                        .take(27)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect()
                };
                text(
                    canvas,
                    16,
                    y + 2,
                    label,
                    if field == index { GREEN } else { MUTED },
                );
                text(canvas, 72, y + 2, &shown, INK);
            }
            button(canvas, 10, 108, 96, "Wi-Fi");
            button(canvas, 112, 108, 96, "USB");
            button(canvas, 214, 108, 96, "BLE");
            button(canvas, 10, 139, 89, "Back");
            text(canvas, 108, 143, "Code for first pairing", MUTED);
        }
        Page::Checkout(checkout) => {
            text(canvas, 10, 32, "pupinUI checkout", INK);
            canvas.fill(10, 56, 300, 24, PANEL);
            let tail: String = checkout
                .chars()
                .rev()
                .take(36)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            text(canvas, 16, 60, &tail, INK);
            text(canvas, 10, 88, "Leave empty to use the default", MUTED);
            button(canvas, 10, 139, 89, "Save");
            button(canvas, 108, 139, 98, "Cancel");
        }
        Page::Diagnostics { lines, offset, .. } => {
            for (row, line) in lines.iter().skip(*offset).take(6).enumerate() {
                text(canvas, 10, 25 + row as i32 * 17, line, INK);
            }
            button(canvas, 10, 139, 89, "Back");
            if lines.len() > 6 {
                text(canvas, 111, 143, "Up / Down to scroll", MUTED);
            }
        }
    }
}

fn options_for(options: &Options) -> Options {
    let mut session = options.clone();
    session.serial = None;
    session.address = None;
    session.wifi = None;
    session.ble = None;
    session
}

pub fn dashboard(options: Options) -> Result<(), String> {
    let mut device = Device::load();
    let mut saved_checkout = checkout_config()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let mut page = Page::Home;
    let mut rebuild = false;
    let mut window = Window::new(
        "megaLink · CardputerZero",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        WindowOptions {
            scale_mode: ScaleMode::UpperLeft,
            ..WindowOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let desktop = crate::x11::Desktop::open()?;
    while window.is_open() {
        window.set_title("megaLink · CardputerZero");
        window.set_target_fps(30);
        let chars = Rc::new(RefCell::new(String::new()));
        window.set_input_callback(Box::new(TextInput(chars.clone())));
        let mut canvas = Canvas::new();
        let mut pixels = vec![0; WINDOW_WIDTH * WINDOW_HEIGHT];
        let mut mouse_down = window.get_mouse_down(MouseButton::Left);
        let mut field = 0;
        let mut code = String::new();
        let mut status = Status::default();
        let mut status_job = None;
        let mut status_tick = Instant::now();
        let mut job: Option<(mpsc::Receiver<Launch>, bool)> = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut simulator = None;
        let mut builds_ui = false;
        let selected = loop {
            if !window.is_open() {
                cancel.store(true, Ordering::Relaxed);
                if let Some((pending, true)) = job {
                    let _ = pending.recv_timeout(Duration::from_secs(8));
                }
                break None;
            }
            if let Some((pending, _)) = &job {
                match poll(pending) {
                    Some(Poll::Ready(Ok((session, child, local_build)))) => {
                        simulator = child;
                        builds_ui = local_build;
                        break Some(session);
                    }
                    Some(Poll::Ready(Err(error))) => {
                        page = diagnostics(error, matches!(page, Page::Connect));
                        job = None;
                    }
                    Some(Poll::Pending) => {}
                    None => {
                        page =
                            diagnostics("Launcher stopped".into(), matches!(page, Page::Connect));
                        job = None;
                    }
                }
            }
            if let Some(pending) = &status_job {
                match poll(pending) {
                    Some(Poll::Ready(value)) => {
                        status = value;
                        status_job = None;
                    }
                    Some(Poll::Pending) => {}
                    None => status_job = None,
                }
            } else if Instant::now() >= status_tick {
                let target = device.clone();
                status_job = Some(worker(move || target.status()));
                status_tick = Instant::now() + Duration::from_secs(7);
            }
            draw(
                &mut canvas,
                &page,
                &status,
                &device,
                &code,
                field,
                job.is_some(),
            );
            paint_menu_pixels(&mut pixels, WINDOW_WIDTH, &canvas);
            window
                .update_with_buffer(&pixels, WINDOW_WIDTH, WINDOW_HEIGHT)
                .map_err(|e| e.to_string())?;
            let down = window.get_mouse_down(MouseButton::Left);
            let click = if down && !mouse_down {
                window.get_mouse_pos(MouseMode::Discard).map(menu_position)
            } else {
                None
            };
            mouse_down = down;
            if job.is_some() {
                chars.borrow_mut().clear();
                continue;
            }
            let mut action = None;
            if rebuild {
                action = Some(Action::Simulator);
                rebuild = false;
            }
            let escape = window.is_key_pressed(Key::Escape, KeyRepeat::No);
            match &mut page {
                Page::Home => {
                    if escape {
                        break None;
                    }
                    if let Some((_, y)) = click {
                        if (66.0..91.0).contains(&y) {
                            action = Some(Action::Simulator);
                        }
                        if (101.0..126.0).contains(&y) {
                            page = Page::Connect;
                        }
                        if (136.0..161.0).contains(&y) {
                            page = Page::Checkout(
                                saved_checkout
                                    .as_ref()
                                    .map(|path| path.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            );
                        }
                    }
                }
                Page::Connect => {
                    let mut input = chars.borrow_mut();
                    if window.is_key_pressed(Key::Tab, KeyRepeat::No) {
                        field = (field + 1) % 4;
                    }
                    let target = match field {
                        0 => &mut device.wifi,
                        1 => &mut code,
                        2 => &mut device.usb,
                        _ => &mut device.bluetooth,
                    };
                    if window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
                        target.pop();
                    }
                    let limit: usize = if field == 1 { 8 } else { 255 };
                    target.extend(
                        input
                            .drain(..)
                            .filter(|ch| {
                                if field == 1 {
                                    ch.is_ascii_digit()
                                } else {
                                    ch.is_ascii_graphic()
                                }
                            })
                            .take(limit.saturating_sub(target.len())),
                    );
                    if window.is_key_pressed(Key::Enter, KeyRepeat::No) {
                        action = Some(match field {
                            2 => Action::Usb,
                            3 => Action::Ble,
                            _ => Action::Wifi,
                        });
                    }
                    if let Some((x, y)) = click {
                        if (27.0..107.0).contains(&y) {
                            field = ((y as usize - 27) / 20).min(3);
                        }
                        if (108.0..133.0).contains(&y) {
                            action = match x as usize {
                                10..106 => Some(Action::Wifi),
                                112..208 => Some(Action::Usb),
                                214..310 => Some(Action::Ble),
                                _ => None,
                            };
                        }
                        if x < 100.0 && y >= 139.0 {
                            page = Page::Home;
                        }
                    }
                    if escape {
                        page = Page::Home;
                    }
                }
                Page::Checkout(checkout_text) => {
                    if window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) {
                        checkout_text.pop();
                    }
                    let capacity = 4096usize.saturating_sub(checkout_text.len());
                    checkout_text.extend(chars.borrow_mut().drain(..).take(capacity));
                    if escape
                        || click.is_some_and(|(x, y)| (108.0..206.0).contains(&x) && y >= 139.0)
                    {
                        page = Page::Home;
                    } else if window.is_key_pressed(Key::Enter, KeyRepeat::No)
                        || click.is_some_and(|(x, y)| (10.0..99.0).contains(&x) && y >= 139.0)
                    {
                        match save_checkout(checkout_text) {
                            Ok(path) => {
                                saved_checkout = path;
                                page = Page::Home;
                            }
                            Err(error) => page = diagnostics(error, false),
                        }
                    }
                }
                Page::Diagnostics {
                    lines,
                    offset,
                    reconnect,
                } => {
                    if window.is_key_pressed(Key::Up, KeyRepeat::Yes) {
                        *offset = offset.saturating_sub(1);
                    }
                    if window.is_key_pressed(Key::Down, KeyRepeat::Yes) {
                        *offset = (*offset + 1).min(lines.len().saturating_sub(6));
                    }
                    if escape || click.is_some_and(|(x, y)| x < 100.0 && y >= 139.0) {
                        page = if *reconnect {
                            Page::Connect
                        } else {
                            Page::Home
                        };
                    }
                }
            }
            chars.borrow_mut().clear();
            if let Some(action) = action {
                let mut session = options_for(&options);
                let target = device.clone();
                let pair_code = std::mem::take(&mut code);
                let local_checkout = saved_checkout.clone();
                let cancelled = cancel.clone();
                job = Some((
                    worker(move || -> Result<_, String> {
                        match action {
                            Action::Simulator => {
                                let source = simulator_source(&session, local_checkout.as_deref())?;
                                let (child, endpoint) = Simulator::start(&source, &cancelled)?;
                                session.address = Some(endpoint);
                                Ok((
                                    session,
                                    Some(child),
                                    matches!(source, SimulatorSource::Checkout(_)),
                                ))
                            }
                            Action::Wifi => {
                                if target.wifi.is_empty() {
                                    return Err("Enter the Cardputer Wi-Fi address and port".into());
                                }
                                if !pair_code.is_empty() {
                                    megalink_client::pair_wifi(
                                        &target.wifi,
                                        &pair_code,
                                        "Desktop viewer",
                                    )?;
                                }
                                session.wifi = Some(target.wifi);
                                Ok((session, None, false))
                            }
                            Action::Ble => {
                                if target.bluetooth.is_empty() {
                                    return Err("Enter the bonded Cardputer BLE address".into());
                                }
                                session.ble = Some(target.bluetooth);
                                Ok((session, None, false))
                            }
                            Action::Usb => {
                                let (_, serial) = crate::status::usb(nonempty(&target.usb));
                                let serial = serial.ok_or(
                                    "Connect one Cardputer via USB ADB or enter its serial",
                                )?;
                                session.serial = Some(serial);
                                Ok((session, None, false))
                            }
                        }
                    }),
                    matches!(action, Action::Simulator),
                ));
            }
        };
        let Some(session) = selected else {
            return Ok(());
        };
        if let Some(serial) = &session.serial {
            device.usb = serial.clone();
        }
        let header = SessionStatus::new(
            device.clone(),
            simulator.is_some(),
            builds_ui,
            if session.ble.is_some() {
                Action::Ble
            } else if session.wifi.is_some() {
                Action::Wifi
            } else if simulator.is_some() {
                Action::Simulator
            } else {
                Action::Usb
            },
        );
        let remote = !header.simulator;
        page = match run(session, Some((&mut window, header, &desktop))) {
            Ok(SessionEnd::Rebuild) => {
                rebuild = true;
                Page::Home
            }
            Ok(SessionEnd::Closed) => Page::Home,
            Err(error) => diagnostics(error, simulator.is_none()),
        };
        drop(simulator);
        if remote && window.is_open() {
            desktop.resize(&window, WINDOW_WIDTH, WINDOW_HEIGHT);
        }
    }
    Ok(())
}

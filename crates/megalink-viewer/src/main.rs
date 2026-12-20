#[cfg(target_os = "linux")]
mod dashboard;
#[cfg(test)]
mod frame_tests;
mod keyboard;
mod layout;
#[cfg(target_os = "linux")]
mod status;
#[cfg(target_os = "linux")]
mod wake_advertisement;
#[cfg(target_os = "linux")]
mod x11;

use megalink_client::{Link, WirelessOpenError, WirelessTarget, describe};
use megalink_proto::{
    Body, Decoder, FailureCode, FramePull, Key, KeyAction, SessionAccess, StatePull, Wake,
};
use minifb::{InputCallback, Key as PcKey, MouseButton, MouseMode, Scale, Window, WindowOptions};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: megalink-viewer [--auto | -s SERIAL | --connect HOST:PORT | --wifi HOST:PORT [--ble MAC] | --ble MAC] [--photo PNG | --bare | --layout compact|handheld|rail|split|wide] [--ui-checkout PATH]";

#[derive(Clone)]
struct Options {
    auto: bool,
    serial: Option<String>,
    address: Option<String>,
    wifi: Option<String>,
    ble: Option<String>,
    photo: Option<PathBuf>,
    style: layout::Style,
    #[cfg(target_os = "linux")]
    ui_checkout: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Option<Self>, String> {
        let mut options = Self {
            auto: false,
            serial: None,
            address: None,
            wifi: None,
            ble: None,
            photo: None,
            style: layout::Style::Compact,
            #[cfg(target_os = "linux")]
            ui_checkout: None,
        };
        let mut args = std::env::args().skip(1);
        let mut bare = false;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--auto" => options.auto = true,
                "-s" => options.serial = Some(args.next().ok_or(USAGE)?),
                "--connect" => options.address = Some(args.next().ok_or(USAGE)?),
                "--ble" => options.ble = Some(args.next().ok_or(USAGE)?),
                "--wifi" => options.wifi = Some(args.next().ok_or(USAGE)?),
                "--photo" => options.photo = Some(args.next().ok_or(USAGE)?.into()),
                #[cfg(target_os = "linux")]
                "--ui-checkout" => options.ui_checkout = Some(args.next().ok_or(USAGE)?.into()),
                "--bare" => bare = true,
                "--layout" => {
                    bare = true;
                    options.style = match args.next().as_deref() {
                        Some("compact") => layout::Style::Compact,
                        Some("handheld") => layout::Style::Handheld,
                        Some("bench" | "rail") => layout::Style::Rail,
                        Some("split") => layout::Style::Split,
                        Some("wide") => layout::Style::Wide,
                        _ => return Err(USAGE.into()),
                    };
                }
                "-h" | "--help" => return Ok(None),
                _ => return Err(USAGE.into()),
            }
        }
        if [
            options.auto,
            options.serial.is_some(),
            options.address.is_some(),
            options.wifi.is_some() || options.ble.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
            > 1
            || bare && options.photo.is_some()
        {
            return Err(USAGE.into());
        }
        if options.auto {
            let (address, peer) = WirelessTarget::saved()?;
            options.wifi = Some(address);
            options.ble = Some(peer);
        }
        if options.address.as_ref().is_some_and(|addr| {
            !addr
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|addr| addr.ip().is_loopback())
        }) {
            return Err(
                "--connect expects a numeric loopback address such as 127.0.0.1:7878".into(),
            );
        }
        if !bare && options.photo.is_none() {
            options.photo = std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".cache/pupinrf/cardputerzero-front.png"))
                .filter(|path| path.is_file());
        }
        Ok(Some(options))
    }
}

#[derive(Default)]
struct Latest {
    revision: u64,
    pixels: Vec<u32>,
    status: Option<String>,
    waiting: Option<FeedWait>,
    stopped: bool,
    access: Option<SessionAccess>,
    transport: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeedWait {
    Display,
    Wifi,
    Ble,
}

impl FeedWait {
    fn label(self) -> &'static str {
        match self {
            Self::Display => "Display asleep. Waiting for wake",
            Self::Ble => "Waiting for BLE",
            Self::Wifi => "Waiting for Wi-Fi",
        }
    }
}

fn wait_for_feed(latest: &Mutex<Latest>, reason: FeedWait) -> Result<(), String> {
    let mut shared = latest.lock().map_err(|_| "viewer state unavailable")?;
    if !shared.pixels.is_empty() {
        shared.pixels.clear();
        shared.revision = shared.revision.wrapping_add(1);
    }
    shared.waiting = Some(reason);
    shared.status = None;
    Ok(())
}

fn connect_wireless(
    target: &WirelessTarget,
    failed_wifi: bool,
    latest: &Mutex<Latest>,
    stop: &AtomicBool,
) -> Result<Option<Link>, String> {
    let waiting = match target {
        WirelessTarget::Ble(_) => FeedWait::Ble,
        WirelessTarget::Wifi {
            fallback: Some(_), ..
        } if failed_wifi => FeedWait::Ble,
        WirelessTarget::Wifi { .. } => FeedWait::Wifi,
    };
    wait_for_feed(latest, waiting)?;
    for attempt in 1..=3 {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let target = target.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result = target.open_once("megalink-viewer", failed_wifi);
            let _ = sender.send(result);
        });
        while !stop.load(Ordering::Relaxed) {
            match receiver.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(link)) => return Ok(Some(link)),
                Ok(Err(WirelessOpenError::Other(error))) => return Err(error),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Wireless connection worker stopped".into());
                }
                Ok(Err(WirelessOpenError::Unreachable(error))) => {
                    if attempt == 3 {
                        return Err(error);
                    }
                    for _ in 0..20 {
                        if stop.load(Ordering::Relaxed) {
                            return Ok(None);
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
    Ok(None)
}

enum FeedError {
    Transport(String),
    Protocol(String),
}

impl From<WirelessOpenError> for FeedError {
    fn from(error: WirelessOpenError) -> Self {
        match error {
            WirelessOpenError::Unreachable(message) => Self::Transport(message),
            WirelessOpenError::Other(message) => Self::Protocol(message),
        }
    }
}

impl FeedError {
    fn message(self) -> String {
        match self {
            Self::Transport(message) | Self::Protocol(message) => message,
        }
    }
}

fn session(
    options: Options,
    commands: mpsc::Receiver<Key>,
    latest: &Mutex<Latest>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let restore = options.wifi.clone().filter(|_| options.auto);
    if let Some(target) = WirelessTarget::new(options.wifi, options.ble) {
        let mut previous = None;
        let mut failures = 0;
        let mut failed_wifi = false;
        while let Some(mut link) = connect_wireless(&target, failed_wifi, latest, stop)? {
            if let Some(old) = &previous {
                megalink_client::check_session(old, link.welcome())?;
            }
            previous = Some(link.welcome().clone());
            let result = loop {
                for _ in commands.try_iter().take(128) {}
                match read_frames(&mut link, &commands, latest, stop, true, restore.as_deref()) {
                    Ok(true) => wait_for_feed(latest, FeedWait::Wifi)?,
                    result => break result,
                }
            };
            failed_wifi = !link.is_ble();
            match result {
                Ok(_) => break,
                Err(FeedError::Protocol(message)) => return Err(message),
                Err(FeedError::Transport(_)) if stop.load(Ordering::Relaxed) => break,
                Err(FeedError::Transport(message)) => {
                    let current = latest.lock().map_err(|_| "viewer state unavailable")?;
                    if !current.pixels.is_empty() || current.waiting == Some(FeedWait::Display) {
                        failures = 0;
                    }
                    failures += 1;
                    if failures >= 3 {
                        return Err(message);
                    }
                }
            }
        }
        return Ok(());
    }
    let mut link = Link::open(options.serial, options.address, "megalink-viewer")?;
    let _ = link.done(Body::Wake(Wake {}), Duration::from_secs(3));
    let _ = link.done(
        Body::Mirror(megalink_proto::Mirror { on: true }),
        Duration::from_secs(3),
    );
    read_frames(&mut link, &commands, latest, stop, false, None)
        .map(|_| ())
        .map_err(FeedError::message)
}

fn read_frames(
    link: &mut Link,
    commands: &mpsc::Receiver<Key>,
    latest: &Mutex<Latest>,
    stop: &AtomicBool,
    wireless: bool,
    restore: Option<&str>,
) -> Result<bool, FeedError> {
    const TIMEOUT: Duration = Duration::from_secs(5);
    const STATE_INTERVAL: Duration = Duration::from_secs(1);

    let access = link.welcome().access();
    {
        let mut shared = latest
            .lock()
            .map_err(|_| FeedError::Protocol("viewer state unavailable".into()))?;
        shared.access = Some(access);
        shared.transport = wireless.then_some(if link.is_ble() { "BLE" } else { "Wi-Fi" });
    }
    let mut held = HashSet::new();
    let mut decoder = Decoder::new();
    let mut screen_on = true;
    let mut first_frame = None;
    let mut frame_request = None;
    let mut state_request = None;
    let mut next_state = Instant::now();
    let mut last_frame: Option<Instant> = None;
    let mut state_failed = false;

    while !stop.load(Ordering::Relaxed) {
        if held.is_empty()
            && let Some(address) = restore
            && link.maintain_wifi(address, true)
        {
            return Ok(true);
        }
        let now = Instant::now();
        if first_frame.is_some_and(|deadline| now >= deadline) {
            return Err(FeedError::Transport("no screen frame received".into()));
        }
        if state_request.is_some_and(|(_, deadline)| now >= deadline) {
            state_request = None;
            state_failed = true;
        }
        if state_failed {
            state_failed = false;
            next_state = now + STATE_INTERVAL;
            if !screen_on
                || (decoder.synced()
                    && last_frame.is_some_and(|frame| now.duration_since(frame) >= TIMEOUT))
            {
                screen_on = true;
                frame_request = None;
                first_frame = None;
                decoder = Decoder::new();
            }
        }
        if wireless && state_request.is_none() && now >= next_state {
            let id = link.send_checked(Body::StatePull(StatePull {}))?;
            state_request = Some((id, now + TIMEOUT));
            next_state = now + STATE_INTERVAL;
        }
        if screen_on && frame_request.is_none() {
            let full = !decoder.synced();
            frame_request = Some(link.send_checked(Body::FramePull(FramePull { full }))?);
            if full {
                first_frame = Some(now + link.frame_timeout());
            }
        }
        for _ in 0..64 {
            if stop.load(Ordering::Relaxed) {
                return Ok(false);
            }
            match commands.try_recv() {
                Ok(key) => {
                    if access != SessionAccess::View && (screen_on || key.action() == KeyAction::Up)
                    {
                        match key.action() {
                            KeyAction::Down => {
                                held.insert(key.name.clone());
                            }
                            KeyAction::Up => {
                                held.remove(&key.name);
                            }
                            _ => {}
                        }
                        link.send_checked(Body::Key(key))?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(false),
            }
        }
        let Some(message) = link.receive_checked(Duration::from_millis(16))? else {
            continue;
        };
        if state_request.is_some_and(|(id, _)| message.id == id) {
            state_request = None;
            match message.body {
                Some(Body::State(state)) if state.screen_on => {
                    screen_on = true;
                    continue;
                }
                Some(Body::State(_)) => {}
                _ => {
                    state_failed = true;
                    continue;
                }
            }
        } else if Some(message.id) == frame_request {
            frame_request = None;
            match message.body {
                Some(Body::Frame(frame)) => {
                    decoder
                        .apply(&frame)
                        .map_err(|err| FeedError::Protocol(err.to_string()))?;
                    last_frame = Some(Instant::now());
                    first_frame = None;
                    let mut shared = latest
                        .lock()
                        .map_err(|_| FeedError::Protocol("viewer state unavailable".into()))?;
                    shared.revision = shared.revision.wrapping_add(1);
                    shared.waiting = None;
                    shared.pixels.clear();
                    shared.pixels.extend(
                        decoder
                            .frame()
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pixel| layout::rgb565(u16::from_le_bytes(*pixel))),
                    );
                    continue;
                }
                Some(Body::Failure(failure)) if wireless && failure.code() == FailureCode::Busy => {
                }
                Some(other) => return Err(FeedError::Protocol(describe(&other))),
                None => return Err(FeedError::Protocol("empty frame reply".into())),
            }
        } else {
            if screen_on
                && let Some(Body::Failure(failure)) = message.body
                && failure.message != "replaced by a newer frame request"
                && let Ok(mut shared) = latest.lock()
            {
                shared.status = Some(describe(&Body::Failure(failure)));
            }
            continue;
        }

        screen_on = false;
        frame_request = None;
        first_frame = None;
        decoder = Decoder::new();
        wait_for_feed(latest, FeedWait::Display).map_err(FeedError::Protocol)?;
    }
    Ok(false)
}

fn send(commands: &mpsc::SyncSender<Key>, key: &str, action: KeyAction) -> Result<(), String> {
    commands
        .try_send(Key {
            name: key.into(),
            action: action as i32,
        })
        .map_err(|e| format!("keyboard: {e}"))
}

type Edges = Rc<RefCell<Vec<(PcKey, bool)>>>;

struct KeyboardInput(Edges);

impl InputCallback for KeyboardInput {
    fn add_char(&mut self, _: u32) {}

    fn set_key_state(&mut self, key: PcKey, down: bool) {
        self.0.borrow_mut().push((key, down));
    }
}

fn composed(name: &str) -> bool {
    name.starts_with("char:") || name.starts_with("ctrl:") || name.starts_with("alt:")
}

enum SessionEnd {
    Closed,
    #[cfg(target_os = "linux")]
    Rebuild,
}

fn run(
    options: Options,
    #[cfg(target_os = "linux")] embedded: Option<(
        &mut Window,
        dashboard::SessionStatus,
        &x11::Desktop,
    )>,
) -> Result<SessionEnd, String> {
    let simulator_layout = options.address.is_some() && options.photo.is_none();
    let layout = layout::Layout::open(options.photo.as_deref(), simulator_layout, options.style)
        .map_err(|e| e.to_string())?;
    let (width, height) = layout.size();
    let mut title = if simulator_layout {
        format!("megaLink · {}", options.style.name())
    } else {
        "megaLink".into()
    };
    #[cfg(target_os = "linux")]
    let (embedded_window, mut header, desktop) = match embedded {
        Some((window, header, desktop)) => (Some(window), Some(header), Some(desktop)),
        None => (None, None, None),
    };
    #[cfg(target_os = "linux")]
    let owned_desktop;
    #[cfg(target_os = "linux")]
    let desktop = if let Some(desktop) = desktop {
        desktop
    } else {
        owned_desktop = x11::Desktop::open()?;
        &owned_desktop
    };
    #[cfg(target_os = "linux")]
    let mut surface =
        dashboard::SessionSurface::new(width, height, header.as_ref(), desktop.available());
    let mut standalone;
    #[cfg(target_os = "linux")]
    let window = if let Some(window) = embedded_window {
        if header.as_ref().is_some_and(|header| !header.simulator) {
            desktop.resize(window, surface.window_size.0, surface.window_size.1);
        }
        window
    } else {
        standalone = session_window(
            &title,
            surface.window_size.0,
            surface.window_size.1,
            Scale::X1,
        )?;
        &mut standalone
    };
    #[cfg(not(target_os = "linux"))]
    let window = {
        let scale = if simulator_layout {
            Scale::X2
        } else {
            Scale::X1
        };
        standalone = session_window(&title, width, height, scale)?;
        &mut standalone
    };
    window.set_title(&title);
    window.set_target_fps(60);
    let edges = Edges::default();
    window.set_input_callback(Box::new(KeyboardInput(edges.clone())));
    let (commands, rx) = mpsc::sync_channel(128);
    let latest = Arc::new(Mutex::new(Latest::default()));
    let shared = latest.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let network_stop = stop.clone();
    let network = std::thread::spawn(move || {
        let result = session(options, rx, &shared, &network_stop);
        if let Ok(mut latest) = shared.lock() {
            latest.stopped = true;
            latest.status = result.err();
        }
    });
    let mut buffer = layout.background();
    let mut revision = 0;
    let mut waiting = None;
    let mut view_only = false;
    #[cfg(target_os = "linux")]
    let mut session_access = None;
    let mut pressed: HashMap<PcKey, String> = HashMap::new();
    let mut down = HashSet::new();
    let mut mods = keyboard::Modifiers::default();
    let mut mouse_down = window.get_mouse_down(MouseButton::Left);
    let mut mouse_key: Option<String> = None;
    let mut indicators = layout::Indicators {
        usb: true,
        charging: 1,
        ..layout::Indicators::default()
    };
    let mut system_pulse_until = Instant::now();
    let result = (|| {
        while window.is_open() {
            {
                let mut frame = latest.lock().map_err(|_| "viewer state unavailable")?;
                if revision != frame.revision {
                    revision = frame.revision;
                    if frame.pixels.is_empty() {
                        buffer = layout.background();
                    } else {
                        layout.place(&frame.pixels, &mut buffer);
                    }
                }
                let waiting_changed = waiting != frame.waiting;
                waiting = frame.waiting;
                let new_access = frame.access.is_some();
                if let Some(access) = frame.access.take() {
                    view_only = access == SessionAccess::View;
                    if !simulator_layout {
                        title = match frame.transport {
                            Some(route) => format!("megaLink · {route} · {}", access.label()),
                            None => format!("megaLink · {}", access.label()),
                        };
                    }
                    #[cfg(target_os = "linux")]
                    {
                        session_access = Some(access);
                    }
                }
                if waiting_changed || new_access {
                    window.set_title(&session_title(&title, waiting));
                }
                if let Some(status) = frame.status.take() {
                    if frame.stopped {
                        return Err(status);
                    }
                    window.set_title(&format!("{title} · {status}"));
                }
                if frame.stopped {
                    return Ok(SessionEnd::Closed);
                }
            }
            indicators.system = Instant::now() < system_pulse_until;
            indicators.sym = mods.layer() == Some("Sym");
            indicators.shift = mods.layer() == Some("Shift")
                || down.contains(&PcKey::LeftShift)
                || down.contains(&PcKey::RightShift);
            indicators.function = mods.layer() == Some("Fn");
            layout.paint_indicators(&mut buffer, &indicators);
            #[cfg(target_os = "linux")]
            {
                surface.paint(
                    header.as_mut(),
                    &buffer,
                    revision != 0 && waiting.is_none(),
                    session_access.map(|access| access.label()),
                    waiting.map(FeedWait::label),
                );
                let (width, height) = surface.window_size;
                window
                    .update_with_buffer(&surface.pixels, width, height)
                    .map_err(|e| e.to_string())?;
                if let Some(header) = &header {
                    let click = window.get_mouse_down(MouseButton::Left) && !mouse_down;
                    let position = window.get_mouse_pos(MouseMode::Discard);
                    if window.is_key_pressed(PcKey::F11, minifb::KeyRepeat::No)
                        || click && position.is_some_and(dashboard::SessionStatus::back_at)
                    {
                        return Ok(SessionEnd::Closed);
                    }
                    if header.simulator
                        && (window.is_key_pressed(PcKey::F10, minifb::KeyRepeat::No)
                            || click && position.is_some_and(dashboard::SessionStatus::restart_at))
                    {
                        return Ok(SessionEnd::Rebuild);
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            window
                .update_with_buffer(&buffer, width, height)
                .map_err(|e| e.to_string())?;
            if view_only || matches!(waiting, Some(FeedWait::Wifi | FeedWait::Ble)) {
                pressed.clear();
                down.clear();
                mouse_key = None;
                mods = keyboard::Modifiers::default();
                mouse_down = window.get_mouse_down(MouseButton::Left);
                edges.borrow_mut().clear();
                continue;
            }
            if !window.is_active() {
                for (_, key) in pressed.drain() {
                    send(&commands, &key, KeyAction::Up)?;
                }
                if let Some(key) = mouse_key.take() {
                    send(&commands, &key, KeyAction::Up)?;
                }
                mouse_down = false;
                down.clear();
                edges.borrow_mut().clear();
                continue;
            }
            for (key, pressed_now) in edges.borrow_mut().drain(..) {
                if !pressed_now {
                    down.remove(&key);
                    if let Some(name) = pressed.remove(&key) {
                        send(&commands, &name, KeyAction::Up)?;
                    }
                    continue;
                }
                let modifier = |a, b| down.contains(&a) || down.contains(&b);
                let name = keyboard::physical(
                    key,
                    modifier(PcKey::LeftShift, PcKey::RightShift),
                    modifier(PcKey::LeftCtrl, PcKey::RightCtrl),
                    modifier(PcKey::LeftAlt, PcKey::RightAlt),
                );
                if down.insert(key)
                    && let Some(name) = name
                {
                    if composed(&name) {
                        send(&commands, &name, KeyAction::Tap)?;
                    } else {
                        send(&commands, &name, KeyAction::Down)?;
                        pressed.insert(key, name);
                    }
                }
            }
            let mouse = window.get_mouse_down(MouseButton::Left);
            if mouse && !mouse_down {
                let position = window.get_mouse_pos(MouseMode::Discard);
                #[cfg(target_os = "linux")]
                let position = position.and_then(|(x, y)| surface.content_position(x, y));
                if let Some(lamp) =
                    position.and_then(|(x, y)| layout.lamp_at(x as usize, y as usize))
                {
                    match lamp {
                        layout::Lamp::Usb => indicators.usb = !indicators.usb,
                        layout::Lamp::System => {
                            system_pulse_until = Instant::now() + Duration::from_millis(450)
                        }
                        layout::Lamp::Charge => indicators.charging = (indicators.charging + 1) % 3,
                    }
                    mouse_key = None;
                } else {
                    mouse_key = position
                        .and_then(|(x, y)| layout.click(x as usize, y as usize))
                        .and_then(|key| mods.apply(&key));
                }
                window.set_title(&mods.layer().map_or_else(
                    || session_title(&title, waiting),
                    |layer| format!("{} · {layer}", session_title(&title, waiting)),
                ));
                if let Some(key) = &mouse_key {
                    if composed(key) {
                        send(&commands, key, KeyAction::Tap)?;
                        mouse_key = None;
                    } else {
                        send(&commands, key, KeyAction::Down)?;
                    }
                }
            }
            if !mouse
                && mouse_down
                && let Some(key) = mouse_key.take()
            {
                send(&commands, &key, KeyAction::Up)?;
            }
            mouse_down = mouse;
        }
        Ok(SessionEnd::Closed)
    })();
    stop.store(true, Ordering::Relaxed);
    drop(commands);
    let _ = network.join();
    result
}

fn session_title(title: &str, waiting: Option<FeedWait>) -> String {
    waiting.map_or_else(
        || title.to_owned(),
        |reason| format!("{title} · {}", reason.label()),
    )
}

fn session_window(
    title: &str,
    width: usize,
    height: usize,
    scale: Scale,
) -> Result<Window, String> {
    Window::new(
        title,
        width,
        height,
        WindowOptions {
            scale,
            #[cfg(target_os = "linux")]
            scale_mode: minifb::ScaleMode::UpperLeft,
            ..WindowOptions::default()
        },
    )
    .map_err(|e| e.to_string())
}

fn main() {
    #[cfg(target_os = "linux")]
    // SAFETY: set before opening X11 or starting any threads. Input uses raw key edges.
    unsafe {
        std::env::set_var("XMODIFIERS", "@im=none");
    }
    let result = dispatch();
    if let Err(error) = result {
        eprintln!("megalink-viewer: {error}");
        std::process::exit(1);
    }
}

fn dispatch() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--simulator-child") => {
            return megalink_sim::run(std::env::args_os().skip(2)).map_err(|e| e.to_string());
        }
        Some("--device-status") => return dashboard::print_status(std::env::args().skip(2)),
        _ => {}
    }
    match Options::parse() {
        #[cfg(target_os = "linux")]
        Ok(Some(options))
            if options.serial.is_none()
                && options.address.is_none()
                && options.wifi.is_none()
                && options.ble.is_none() =>
        {
            dashboard::dashboard(options)
        }
        Ok(Some(options)) => run(
            options,
            #[cfg(target_os = "linux")]
            None,
        )
        .map(|_| ()),
        Ok(None) => {
            println!("{USAGE}");
            Ok(())
        }
        Err(error) => Err(error),
    }
}

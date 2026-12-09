#[cfg(target_os = "linux")]
mod dashboard;
mod keyboard;
mod layout;
#[cfg(target_os = "linux")]
mod status;
#[cfg(target_os = "linux")]
mod wake_advertisement;

use megalink_client::{Link, describe};
use megalink_proto::{Body, Decoder, FramePull, Key, KeyAction, SessionAccess, Wake};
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

const USAGE: &str = "usage: megalink-viewer [-s SERIAL | --connect HOST:PORT | --wifi HOST:PORT] [--photo PNG | --bare | --layout compact|handheld|rail|split|wide] [--ui-checkout PATH]";

#[derive(Clone)]
struct Options {
    serial: Option<String>,
    address: Option<String>,
    wifi: Option<String>,
    photo: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    ui_checkout: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Option<Self>, String> {
        let mut options = Self {
            serial: None,
            address: None,
            wifi: None,
            photo: None,
            #[cfg(target_os = "linux")]
            ui_checkout: None,
        };
        let mut args = std::env::args().skip(1);
        let mut bare = false;
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "-s" => options.serial = Some(args.next().ok_or(USAGE)?),
                "--connect" => options.address = Some(args.next().ok_or(USAGE)?),
                "--wifi" => options.wifi = Some(args.next().ok_or(USAGE)?),
                "--photo" => options.photo = Some(args.next().ok_or(USAGE)?.into()),
                #[cfg(target_os = "linux")]
                "--ui-checkout" => options.ui_checkout = Some(args.next().ok_or(USAGE)?.into()),
                "--bare" => bare = true,
                "-h" | "--help" => return Ok(None),
                _ => return Err(USAGE.into()),
            }
        }
        if [
            options.serial.is_some(),
            options.address.is_some(),
            options.wifi.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
            > 1
            || bare && options.photo.is_some()
        {
            return Err(USAGE.into());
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
    sequence: u64,
    pixels: Vec<u32>,
    status: Option<String>,
    stopped: bool,
    access: Option<SessionAccess>,
}

fn session(
    options: Options,
    commands: mpsc::Receiver<Key>,
    latest: &Mutex<Latest>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let wifi = options.wifi.is_some();
    let mut link = if let Some(address) = options.wifi {
        Link::open_wifi(&address, "megalink-viewer")?
    } else {
        Link::open(options.serial, options.address, "megalink-viewer")?
    };
    let access = link.welcome().access();
    latest
        .lock()
        .map_err(|_| "viewer state unavailable")?
        .access = Some(access);
    if !wifi {
        let _ = link.done(Body::Wake(Wake {}), Duration::from_secs(3));
        let _ = link.done(
            Body::Mirror(megalink_proto::Mirror { on: true }),
            Duration::from_secs(3),
        );
    }
    let mut decoder = Decoder::new();
    let first_frame = Instant::now() + Duration::from_secs(5);
    let mut pull = link.send(Body::FramePull(FramePull { full: true }))?;
    while !stop.load(Ordering::Relaxed) {
        if !decoder.synced() && Instant::now() >= first_frame {
            return Err("no screen frame received".into());
        }
        for _ in 0..64 {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            match commands.try_recv() {
                Ok(key) => {
                    if access != SessionAccess::View {
                        link.send(Body::Key(key))?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        let Some(message) = link.receive(Duration::from_millis(16))? else {
            continue;
        };
        if message.id == pull {
            let Some(Body::Frame(frame)) = message.body else {
                return Err(message
                    .body
                    .as_ref()
                    .map_or_else(|| "empty frame reply".into(), describe));
            };
            decoder.apply(&frame).map_err(|err| err.to_string())?;
            {
                let mut shared = latest.lock().map_err(|_| "viewer state unavailable")?;
                shared.sequence = frame.seq;
                shared.pixels.clear();
                shared.pixels.extend(
                    decoder
                        .frame()
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|pixel| layout::rgb565(u16::from_le_bytes(*pixel))),
                );
            }
            pull = link.send(Body::FramePull(FramePull { full: false }))?;
        } else if let Some(body @ Body::Failure(_)) = message.body
            && let Ok(mut shared) = latest.lock()
        {
            shared.status = Some(describe(&body));
        }
    }
    Ok(())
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
    #[cfg(target_os = "linux")] mut embedded: Option<(&mut Window, dashboard::SessionStatus)>,
) -> Result<SessionEnd, String> {
    let simulator_layout = options.address.is_some() && options.photo.is_none();
    let layout = layout::Layout::open(options.photo.as_deref()).map_err(|e| e.to_string())?;
    let (width, height) = layout.size();
    let mut title: String = if simulator_layout {
        "megaLink · Simulator".into()
    } else {
        "megaLink".into()
    };
    let scale = if simulator_layout {
        Scale::X2
    } else {
        Scale::X1
    };
    #[cfg(target_os = "linux")]
    let (embedded_window, mut header) = embedded.take().unzip();
    let mut standalone;
    #[cfg(target_os = "linux")]
    let window = if let Some(window) = embedded_window {
        window
    } else {
        standalone = session_window(&title, width, height, scale)?;
        &mut standalone
    };
    #[cfg(not(target_os = "linux"))]
    let window = {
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
    #[cfg(target_os = "linux")]
    let mut surface = header
        .as_ref()
        .map(|header| dashboard::SessionSurface::new(width, height, header.height()));
    let mut sequence = 0;
    let mut view_only = false;
    #[cfg(target_os = "linux")]
    let mut session_access = None;
    let mut pressed: HashMap<PcKey, String> = HashMap::new();
    let mut down = HashSet::new();
    let mut mods = keyboard::Modifiers::default();
    let mut mouse_down = window.get_mouse_down(MouseButton::Left);
    let mut mouse_key: Option<String> = None;
    let result = (|| {
        while window.is_open() {
            {
                let mut frame = latest.lock().map_err(|_| "viewer state unavailable")?;
                if sequence != frame.sequence {
                    sequence = frame.sequence;
                    layout.place(&frame.pixels, &mut buffer);
                }
                if let Some(access) = frame.access.take() {
                    view_only = access == SessionAccess::View;
                    if !simulator_layout {
                        title = format!("megaLink · {}", access.label());
                    }
                    #[cfg(target_os = "linux")]
                    {
                        session_access = Some(access);
                    }
                    window.set_title(&title);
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
            #[cfg(target_os = "linux")]
            if let Some((header, surface)) = header.as_mut().zip(surface.as_mut()) {
                surface.paint(
                    header,
                    &buffer,
                    sequence != 0,
                    session_access.map(|access| access.label()),
                );
                window
                    .update_with_buffer(
                        &surface.pixels,
                        dashboard::WINDOW_WIDTH,
                        dashboard::WINDOW_HEIGHT,
                    )
                    .map_err(|e| e.to_string())?;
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
            } else {
                window
                    .update_with_buffer(&buffer, width, height)
                    .map_err(|e| e.to_string())?;
            }
            #[cfg(not(target_os = "linux"))]
            window
                .update_with_buffer(&buffer, width, height)
                .map_err(|e| e.to_string())?;
            if view_only {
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
                let position = position.and_then(|(x, y)| match &surface {
                    Some(surface) => surface.content_position(x, y),
                    None => Some((x, y)),
                });
                mouse_key = position
                    .and_then(|(x, y)| layout.click(x as usize, y as usize))
                    .and_then(|key| mods.apply(&key));
                window.set_title(
                    &mods
                        .layer()
                        .map_or_else(|| title.clone(), |layer| format!("{title} · {layer}")),
                );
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
            if options.serial.is_none() && options.address.is_none() && options.wifi.is_none() =>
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

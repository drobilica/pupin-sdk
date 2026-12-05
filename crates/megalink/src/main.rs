//! megalink: drive a pupinOS device from a PC over megaLink. MIT licensed.

use megalink_proto::*;
use pupin_engine::api::TextApi;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const SOCKET: &str = "/run/megalink/megalink.sock";
/// How long a call that goes on after its reply, such as a Wi-Fi connect, is waited for.
const PENDING_WAIT: Duration = Duration::from_secs(60);
const USAGE: &str = "usage: megalink [-s SERIAL | --connect HOST:PORT] STEP...

Reaches the device through USB debugging (adb forward) unless --connect is given.

steps:
  key:NAME          tap a key (up down left right enter esc back tab help, char:x, ctrl:c,
                    alt:x, page-up, volume-up, ..., or one character)
  down:NAME up:NAME hold and release a key
  long:NAME:MS      hold a key for MS milliseconds
  type:TEXT         tap each character of TEXT
  text              print the screen as text (apps built on pupin-gfx)
  shot:FILE.png     save the screen
  until:TEXT[:MS]   wait until the screen text contains TEXT (10 s by default)
  settle[:MS]       wait until the screen has been still for MS (50) milliseconds
  wait:MS           sleep
  state             print the foreground app, screen, lock and mirror state
  apps              list installed apps
  start:APP stop    start an app by id, stop the one in front
  mirror:on|off     mirror mode on the device: dimmed, DBG, its own keys locked
  wake              turn the screen on
  engines           list the device's engines
  call:ENGINE:WORDS call an engine, e.g. call:test:set 5 (megalink --help lists each API)
  watch:ENGINE:MS   print an engine's events for MS milliseconds";

struct Link {
    stream: TcpStream,
    reader: Reader,
    next: u32,
    forward: Option<(Option<String>, u16)>,
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some((serial, port)) = self.forward.take() {
            let _ = adb(&serial).args(["forward", "--remove", &format!("tcp:{port}")]).output();
        }
    }
}

fn adb(serial: &Option<String>) -> Command {
    let mut c = Command::new("adb");
    if let Some(s) = serial {
        c.args(["-s", s]);
    }
    c
}

impl Link {
    fn open(serial: Option<String>, connect: Option<String>) -> Result<Link, String> {
        let (addr, forward) = match connect {
            Some(a) => (a, None),
            None => {
                let out = adb(&serial).args(["forward", "tcp:0", &format!("localfilesystem:{SOCKET}")]).output().map_err(|e| format!("adb: {e}"))?;
                if !out.status.success() {
                    return Err(format!("adb forward: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
                let port: u16 = String::from_utf8_lossy(&out.stdout).trim().parse().map_err(|_| "adb forward gave no port".to_string())?;
                (format!("127.0.0.1:{port}"), Some((serial, port)))
            }
        };
        let stream = match TcpStream::connect(&addr) {
            Ok(s) => s,
            Err(e) => {
                if let Some((serial, port)) = &forward {
                    let _ = adb(serial).args(["forward", "--remove", &format!("tcp:{port}")]).output();
                }
                return Err(format!("{addr}: {e}"));
            }
        };
        stream.set_nodelay(true).ok();
        let mut link = Link { stream, reader: Reader::new(), next: 0, forward };
        match link.ask(Body::Hello(Hello { version: VERSION, caps: 0, client: "megalink-cli".into() }), Duration::from_secs(5))? {
            Body::Welcome(_) => Ok(link),
            other => Err(format!("no welcome: {}", describe(&other))),
        }
    }

    fn ask(&mut self, body: Body, timeout: Duration) -> Result<Body, String> {
        self.next += 1;
        let id = self.next;
        let bytes = Envelope::new(id, body).to_wire().map_err(|e| e.to_string())?;
        self.stream.write_all(&bytes).map_err(|e| format!("send: {e}"))?;
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 65536];
        loop {
            while let Some(m) = self.reader.next_message().map_err(|e| e.to_string())? {
                if m.id == id {
                    return m.body.ok_or_else(|| "empty reply".to_string());
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("no answer from the device".into());
            }
            self.stream.set_read_timeout(Some(left)).ok();
            let n = self.stream.read(&mut buf).map_err(|e| match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => "no answer from the device".to_string(),
                _ => format!("receive: {e}"),
            })?;
            if n == 0 {
                return Err("the device closed the connection (is megaLink on? /usr/lib/pupinos/megalinkctl enable)".into());
            }
            self.reader.push(&buf[..n]);
        }
    }

    fn done(&mut self, body: Body, timeout: Duration) -> Result<(), String> {
        match self.ask(body, timeout)? {
            Body::Done(_) => Ok(()),
            other => Err(describe(&other)),
        }
    }

    /// Hands each engine event to `seen` as it arrives, until `deadline` or until `seen` breaks.
    fn engine_events(&mut self, deadline: Instant, mut seen: impl FnMut(EngineEvent) -> ControlFlow<()>) -> Result<(), String> {
        let mut buf = [0u8; 65536];
        loop {
            while let Some(m) = self.reader.next_message().map_err(|e| e.to_string())? {
                if let (0, Some(Body::EngineEvent(e))) = (m.id, m.body)
                    && seen(e).is_break()
                {
                    return Ok(());
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            self.stream.set_read_timeout(Some(left)).ok();
            match self.stream.read(&mut buf) {
                Ok(0) => return Err("the device closed the connection".into()),
                Ok(n) => self.reader.push(&buf[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(()),
                Err(e) => return Err(format!("receive: {e}")),
            }
        }
    }

    fn key(&mut self, name: &str, action: KeyAction) -> Result<(), String> {
        self.done(Body::Key(Key { name: name.into(), action: action as i32 }), Duration::from_secs(5))
    }
}

fn describe(b: &Body) -> String {
    match b {
        Body::Failure(f) => {
            let code = FailureCode::try_from(f.code).map(|c| format!("{c:?}")).unwrap_or_else(|_| f.code.to_string());
            if f.message.is_empty() { code } else { format!("{code}: {}", f.message) }
        }
        other => format!("unexpected {other:?}"),
    }
}

fn png(path: &str, frame: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut enc = png::Encoder::new(file, WIDTH as u32, HEIGHT as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let rgb: Vec<u8> = frame
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|p| {
            let v = u16::from_le_bytes(*p);
            let (r, g, b) = ((v >> 11) as u8, ((v >> 5) & 63) as u8, (v & 31) as u8);
            [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
        })
        .collect();
    let mut w = enc.write_header().map_err(|e| format!("{path}: {e}"))?;
    w.write_image_data(&rgb).and_then(|_| w.finish()).map_err(|e| format!("{path}: {e}"))
}

/// Splits `until:TEXT[:MS]`; a trailing number that does not fit is an error, not text.
fn until_arg(arg: &str) -> Result<(&str, u32), String> {
    match arg.rsplit_once(':') {
        Some((text, t)) if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => {
            let t: u32 = t.parse().map_err(|_| format!("timeout too long: {t}"))?;
            Ok((text, if t == 0 { 10_000 } else { t }))
        }
        _ => Ok((arg, 10_000)),
    }
}

/// Catches typos before anything is sent to the device.
fn check(s: &str) -> Result<(), String> {
    let (cmd, arg) = s.split_once(':').map_or((s, ""), |(c, a)| (c, a));
    let need = |ok: bool, what: &str| if ok { Ok(()) } else { Err(format!("{s:?}: {what}")) };
    match cmd {
        "key" | "down" | "up" | "start" => need(!arg.is_empty(), "needs a value"),
        "type" | "text" | "state" | "apps" | "stop" | "wake" | "engines" => Ok(()),
        "call" => engine_arg(arg, "call:ENGINE:WORDS").and_then(|(api, words)| api.parse(words)).map(drop).map_err(|e| format!("{s:?}: {e}")),
        "watch" => engine_arg(arg, "watch:ENGINE:MS").and_then(|(_, t)| ms(t)).map(drop).map_err(|e| format!("{s:?}: {e}")),
        "long" => need(arg.rsplit_once(':').is_some_and(|(_, t)| t.parse::<u64>().is_ok()), "long:NAME:MS"),
        "shot" => need(!arg.is_empty(), "shot:FILE.png"),
        "until" => until_arg(arg).map(|_| ()),
        "settle" => need(arg.is_empty() || arg.parse::<u32>().is_ok(), "settle[:MS]"),
        "wait" => need(arg.parse::<u64>().is_ok(), "wait:MS"),
        "mirror" => need(arg == "on" || arg == "off", "mirror:on or mirror:off"),
        _ => Err(format!("unknown step {s:?}")),
    }
}

/// `ENGINE:REST` as the engine's text API and the rest.
fn engine_arg<'a>(arg: &'a str, form: &str) -> Result<(&'static dyn TextApi, &'a str), String> {
    let (engine, rest) = arg.split_once(':').ok_or(form)?;
    let api = pupin_engine::api::text(engine).ok_or_else(|| format!("no API known for engine {engine:?}"))?;
    Ok((api, rest))
}

fn ms(s: &str) -> Result<Duration, String> {
    s.parse::<u64>().map(Duration::from_millis).map_err(|_| format!("not milliseconds: {s:?}"))
}

fn step(link: &mut Link, s: &str) -> Result<(), String> {
    let (cmd, arg) = s.split_once(':').map_or((s, ""), |(c, a)| (c, a));
    match cmd {
        "key" => link.key(arg, KeyAction::Tap),
        "down" => link.key(arg, KeyAction::Down),
        "up" => link.key(arg, KeyAction::Up),
        "long" => {
            let (name, t) = arg.rsplit_once(':').ok_or("long:NAME:MS")?;
            link.key(name, KeyAction::Down)?;
            std::thread::sleep(ms(t)?);
            link.key(name, KeyAction::Up)
        }
        "type" => arg.chars().try_for_each(|c| match c {
            '\n' => link.key("enter", KeyAction::Tap),
            '\t' => link.key("tab", KeyAction::Tap),
            c => link.key(&format!("char:{c}"), KeyAction::Tap),
        }),
        "text" => match link.ask(Body::TextPull(TextPull {}), Duration::from_secs(5))? {
            Body::Text(t) if t.available => {
                println!("{}", t.text.trim_end());
                Ok(())
            }
            Body::Text(_) => Err("the app in front gives no screen text".into()),
            other => Err(describe(&other)),
        },
        "shot" => {
            if arg.is_empty() {
                return Err("shot:FILE.png".into());
            }
            match link.ask(Body::FramePull(FramePull { full: true }), Duration::from_secs(5))? {
                Body::Frame(f) => {
                    let mut d = Decoder::new();
                    d.apply(&f).map_err(|e| e.to_string())?;
                    png(arg, d.frame())
                }
                other => Err(describe(&other)),
            }
        }
        "until" => {
            let (text, t) = until_arg(arg)?;
            link.done(Body::Until(Until { text: text.into(), timeout_ms: t }), Duration::from_millis(u64::from(t) + 5000))
        }
        "settle" => {
            let quiet: u32 = if arg.is_empty() { 50 } else { arg.parse().map_err(|_| format!("not milliseconds: {arg:?}"))? };
            let timeout = quiet.saturating_add(10_000);
            link.done(Body::Settle(Settle { quiet_ms: quiet, timeout_ms: timeout }), Duration::from_millis(u64::from(timeout) + 5000))
        }
        "wait" => {
            std::thread::sleep(ms(arg)?);
            Ok(())
        }
        "state" => match link.ask(Body::StatePull(StatePull {}), Duration::from_secs(5))? {
            Body::State(st) => {
                let fg = if st.foreground.is_empty() { "home" } else { &st.foreground };
                println!("foreground {fg}, screen {}, {}, mirror {}", if st.screen_on { "on" } else { "off" }, if st.locked { "locked" } else { "unlocked" }, if st.mirror { "on" } else { "off" });
                Ok(())
            }
            other => Err(describe(&other)),
        },
        "apps" => match link.ask(Body::AppsPull(AppsPull {}), Duration::from_secs(5))? {
            Body::Apps(a) => {
                for app in a.apps {
                    println!("{}\t{}{}", app.id, app.name, if app.running { "\t(running)" } else { "" });
                }
                Ok(())
            }
            other => Err(describe(&other)),
        },
        "start" => link.done(Body::AppStart(AppStart { id: arg.into() }), Duration::from_secs(5)),
        "stop" => link.done(Body::AppStop(AppStop {}), Duration::from_secs(5)),
        "mirror" => match arg {
            "on" | "off" => link.done(Body::Mirror(Mirror { on: arg == "on" }), Duration::from_secs(5)),
            _ => Err("mirror:on or mirror:off".into()),
        },
        "wake" => link.done(Body::Wake(Wake {}), Duration::from_secs(5)),
        "engines" => match link.ask(Body::EnginesPull(EnginesPull {}), Duration::from_secs(5))? {
            Body::Engines(e) => {
                e.names.iter().for_each(|n| println!("{n}"));
                Ok(())
            }
            other => Err(describe(&other)),
        },
        "call" => {
            let (api, words) = engine_arg(arg, "call:ENGINE:WORDS")?;
            let mut data = api.parse(words)?;
            if api.input(&data, String::new()).is_some() {
                let mut input = String::new();
                std::io::stdin().read_to_string(&mut input).map_err(|e| format!("stdin: {e}"))?;
                data = api.input(&data, input).unwrap_or(data);
            }
            let control = api.needs_control(&data);
            link.done(Body::EngineWatch(EngineWatch { engine: api.engine().into() }), Duration::from_secs(5))?;
            let reply = match link.ask(Body::EngineCall(EngineCall { engine: api.engine().into(), data: data.clone(), control }), Duration::from_secs(10))? {
                Body::EngineReply(r) => r.data,
                other => return Err(describe(&other)),
            };
            println!("{}", api.reply(&reply));
            if !api.pending(&data, &reply) {
                return Ok(());
            }
            let mut outcome = Err(format!("no answer from {} within {} s", api.engine(), PENDING_WAIT.as_secs()));
            link.engine_events(Instant::now() + PENDING_WAIT, |e| {
                if e.engine != api.engine() {
                    return ControlFlow::Continue(());
                }
                match api.finished(&data, &e.data) {
                    Some(done) => {
                        outcome = done;
                        ControlFlow::Break(())
                    }
                    None => {
                        println!("{}", api.event(&e.data));
                        ControlFlow::Continue(())
                    }
                }
            })?;
            outcome.map(|done| println!("{done}"))
        }
        "watch" => {
            let (api, ms_text) = engine_arg(arg, "watch:ENGINE:MS")?;
            let until = Instant::now() + ms(ms_text)?;
            link.done(Body::EngineWatch(EngineWatch { engine: api.engine().into() }), Duration::from_secs(5))?;
            link.engine_events(until, |e| {
                if e.engine == api.engine() {
                    println!("{}", api.event(&e.data));
                }
                ControlFlow::Continue(())
            })
        }
        _ => Err(format!("unknown step {s:?}")),
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let (mut serial, mut connect) = (None, None);
    while let Some(a) = args.peek() {
        match a.as_str() {
            "-s" => {
                args.next();
                serial = args.next();
            }
            "--connect" => {
                args.next();
                connect = args.next();
            }
            "-h" | "--help" => {
                println!("{USAGE}\n\nengine APIs:");
                for api in pupin_engine::api::all() {
                    println!("  {:<17} {}", api.engine(), api.usage());
                }
                return ExitCode::SUCCESS;
            }
            _ => break,
        }
    }
    let steps: Vec<String> = args.collect();
    if steps.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    if let Some(e) = steps.iter().find_map(|s| check(s).err()) {
        eprintln!("megalink: {e}");
        return ExitCode::from(2);
    }
    let mut link = match Link::open(serial, connect) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("megalink: {e}");
            return ExitCode::FAILURE;
        }
    };
    let keys = steps.iter().any(|s| ["key:", "down:", "up:", "long:", "type:"].iter().any(|p| s.starts_with(p)));
    if keys && let Err(e) = step(&mut link, "wake") {
        eprintln!("megalink: wake: {e}");
    }
    for s in &steps {
        if let Err(e) = step(&mut link, s) {
            eprintln!("megalink: {s}: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

//! megalink: drive a pupinOS device from a PC over megaLink. MIT licensed.

mod backup;
use megalink_client::{Link, WirelessTarget, describe};
use megalink_proto::*;
use pupin_engine::api::TextApi;
use std::io::Read;
use std::ops::ControlFlow;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// How long a call that goes on after its reply, such as a Wi-Fi connect, is waited for.
const PENDING_WAIT: Duration = Duration::from_secs(60);
const USAGE: &str = "usage: megalink [--auto | -s SERIAL | --connect HOST:PORT | --wifi HOST:PORT [--ble MAC] | --ble MAC] STEP...
       megalink --remember --wifi HOST:PORT --ble MAC
       megalink --pair HOST:PORT [--name NAME]
       megalink subghz-verify:DIR  check a local snapshot offline

Use --auto for the remembered device, BLE-assisted Wi-Fi wake and return.
For automatic fallback, pass both --wifi and --ble for the same device.
Use --ble with a bonded, enrolled Linux LE peer. Uses USB debugging by default. Use --connect for a local simulator and --wifi for a paired device.

steps:
  key:NAME          tap a key (up down left right enter esc back tab help, char:x, ctrl:c,
                    alt:x, page-up, volume-up, ..., or one character)
  down:NAME up:NAME hold and release a key
  long:NAME:MS      hold a key for MS milliseconds
  type:TEXT         tap each character of TEXT
  text              print the screen as text (apps built on pupin-gfx)
  subghz-preview:DIR check a restore for conflicts without writing
  subghz-restore:DIR add missing files, never replace
  subghz-backup:DIR save and verify signals, remote maps and annotations in a new private folder
  shot:FILE.png     save the screen
  until:TEXT[:MS]   wait until the screen text contains TEXT (10 s by default)
  settle[:MS]       wait until the screen has been still for MS (50) milliseconds
  wait:MS           sleep
  access            print the permission granted to this session
  state             print the foreground app, screen, lock and mirror state
  apps              list installed apps
  start:APP stop    start an app by id, stop the one in front
  mirror:on|off     mirror mode on the device: dimmed, DBG, its own keys locked
  wake              turn the screen on
  engines           list the device's engines
  call:ENGINE:WORDS call an engine, e.g. call:test:set 5 (megalink --help lists each API)
  watch:ENGINE:MS   print an engine's events for MS milliseconds";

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
    w.write_image_data(&rgb)
        .and_then(|_| w.finish())
        .map_err(|e| format!("{path}: {e}"))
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
    let need = |ok: bool, what: &str| {
        if ok {
            Ok(())
        } else {
            Err(format!("{s:?}: {what}"))
        }
    };
    match cmd {
        "key" | "down" | "up" | "start" => need(!arg.is_empty(), "needs a value"),
        "type" | "text" | "state" | "access" | "apps" | "stop" | "wake" | "engines" => Ok(()),
        "call" => engine_arg(arg, "call:ENGINE:WORDS")
            .and_then(|(api, words)| api.parse(words))
            .map(drop)
            .map_err(|e| format!("{s:?}: {e}")),
        "watch" => engine_arg(arg, "watch:ENGINE:MS")
            .and_then(|(_, t)| ms(t))
            .map(drop)
            .map_err(|e| format!("{s:?}: {e}")),
        "long" => need(
            arg.rsplit_once(':')
                .is_some_and(|(_, t)| t.parse::<u64>().is_ok()),
            "long:NAME:MS",
        ),
        "subghz-restore" | "subghz-preview" | "subghz-backup" => need(!arg.is_empty(), "subghz-backup:DIR"),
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
    let api = pupin_engine::api::text(engine)
        .ok_or_else(|| format!("no API known for engine {engine:?}"))?;
    Ok((api, rest))
}

fn ms(s: &str) -> Result<Duration, String> {
    s.parse::<u64>()
        .map(Duration::from_millis)
        .map_err(|_| format!("not milliseconds: {s:?}"))
}

fn step(link: &mut Link, s: &str) -> Result<(), String> {
    let (cmd, arg) = s.split_once(':').map_or((s, ""), |(c, a)| (c, a));
    match cmd {
        "subghz-restore" | "subghz-preview" => backup::restore(link,std::path::Path::new(arg),cmd=="subghz-preview"),
        "subghz-backup" => backup::export(link, std::path::Path::new(arg)),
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
            match link.ask(
                Body::FramePull(FramePull { full: true }),
                link.frame_timeout(),
            )? {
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
            link.done(
                Body::Until(Until {
                    text: text.into(),
                    timeout_ms: t,
                }),
                Duration::from_millis(u64::from(t) + 5000),
            )
        }
        "settle" => {
            let quiet: u32 = if arg.is_empty() {
                50
            } else {
                arg.parse()
                    .map_err(|_| format!("not milliseconds: {arg:?}"))?
            };
            let timeout = quiet.saturating_add(10_000);
            link.done(
                Body::Settle(Settle {
                    quiet_ms: quiet,
                    timeout_ms: timeout,
                }),
                Duration::from_millis(u64::from(timeout) + 5000),
            )
        }
        "wait" => {
            std::thread::sleep(ms(arg)?);
            Ok(())
        }
        "access" => {
            println!("{}", link.welcome().access().label());
            Ok(())
        }
        "state" => match link.ask(Body::StatePull(StatePull {}), Duration::from_secs(5))? {
            Body::State(st) => {
                let fg = if st.foreground.is_empty() {
                    "home"
                } else {
                    &st.foreground
                };
                println!(
                    "foreground {fg}, screen {}, {}, mirror {}",
                    if st.screen_on { "on" } else { "off" },
                    if st.locked { "locked" } else { "unlocked" },
                    if st.mirror { "on" } else { "off" }
                );
                Ok(())
            }
            other => Err(describe(&other)),
        },
        "apps" => match link.ask(Body::AppsPull(AppsPull {}), Duration::from_secs(5))? {
            Body::Apps(a) => {
                for app in a.apps {
                    println!(
                        "{}\t{}{}",
                        app.id,
                        app.name,
                        if app.running { "\t(running)" } else { "" }
                    );
                }
                Ok(())
            }
            other => Err(describe(&other)),
        },
        "start" => link.done(
            Body::AppStart(AppStart { id: arg.into() }),
            Duration::from_secs(5),
        ),
        "stop" => link.done(Body::AppStop(AppStop {}), Duration::from_secs(5)),
        "mirror" => match arg {
            "on" | "off" => link.done(
                Body::Mirror(Mirror { on: arg == "on" }),
                Duration::from_secs(5),
            ),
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
                std::io::stdin()
                    .read_to_string(&mut input)
                    .map_err(|e| format!("stdin: {e}"))?;
                data = api.input(&data, input).unwrap_or(data);
            }
            let control = api.needs_control(&data);
            link.done(
                Body::EngineWatch(EngineWatch {
                    engine: api.engine().into(),
                }),
                Duration::from_secs(5),
            )?;
            if api.engine() == pupin_engine::api::subghz::NAME && data == api.parse("stop")? {
                let snapshot = match link.ask(
                    Body::EngineCall(EngineCall {
                        engine: api.engine().into(),
                        data: api.parse("get")?,
                        control: false,
                    }),
                    Duration::from_secs(5),
                )? {
                    Body::EngineReply(r) => r.data,
                    other => return Err(describe(&other)),
                };
                let Some(bound) = pupin_engine::api::subghz::stop_current(&snapshot)? else {
                    println!("{}", api.reply(&snapshot));
                    return Ok(());
                };
                data = bound;
            }
            let reply = match link.ask(
                Body::EngineCall(EngineCall {
                    engine: api.engine().into(),
                    data: data.clone(),
                    control,
                }),
                Duration::from_secs(10),
            )? {
                Body::EngineReply(r) => r.data,
                other => return Err(describe(&other)),
            };
            println!("{}", api.reply(&reply));
            if !api.pending(&data, &reply) {
                return Ok(());
            }
            let mut outcome = Err(format!(
                "no answer from {} within {} s",
                api.engine(),
                PENDING_WAIT.as_secs()
            ));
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
            link.done(
                Body::EngineWatch(EngineWatch {
                    engine: api.engine().into(),
                }),
                Duration::from_secs(5),
            )?;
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
    let standalone = args.len() == 1;
    if let Some(dir) = args.peek().and_then(|s| s.strip_prefix("subghz-verify:")) {
        if dir.is_empty() || !standalone {
            eprintln!("usage: megalink subghz-verify:DIR");
            return ExitCode::from(2);
        }
        return match backup::verify(std::path::Path::new(dir)) {
            Ok(report) => {
                println!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Snapshot verification failed: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let (mut serial, mut connect, mut wifi, mut pair, mut name) = (None, None, None, None, None);
    let mut ble = None;
    let mut auto = false;
    let mut remember = false;
    while let Some(a) = args.peek() {
        let destination = match a.as_str() {
            "--auto" | "--remember" => {
                if a == "--auto" {
                    auto = true;
                } else {
                    remember = true;
                }
                args.next();
                continue;
            }
            "-s" => &mut serial,
            "--connect" => &mut connect,
            "--wifi" => &mut wifi,
            "--ble" => &mut ble,
            "--pair" => &mut pair,
            "--name" => &mut name,
            "-h" | "--help" => {
                println!("{USAGE}\n\nengine APIs:");
                for api in pupin_engine::api::all() {
                    println!("  {:<17} {}", api.engine(), api.usage());
                }
                return ExitCode::SUCCESS;
            }
            _ => break,
        };
        args.next();
        let Some(arg) = args.next() else {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        };
        *destination = Some(arg);
    }
    if [
        serial.is_some(),
        connect.is_some(),
        wifi.is_some() || ble.is_some(),
        pair.is_some(),
        auto,
    ]
    .into_iter()
    .filter(|set| *set)
    .count()
        > 1
        || name.is_some() && pair.is_none()
    {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    if remember {
        let (Some(address), Some(peer), None) = (&wifi, &ble, args.next()) else {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        };
        return match WirelessTarget::remember(address, peer) {
            Ok(()) => {
                println!("Device saved for --auto");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("megalink: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(address) = pair {
        if args.next().is_some() {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        eprintln!("Enter the eight-digit code shown on the CardputerZero.");
        let mut code = zeroize::Zeroizing::new(String::new());
        let result = std::io::stdin()
            .read_line(&mut code)
            .map_err(|err| err.to_string())
            .and_then(|_| {
                megalink_client::pair_wifi(&address, code.trim(), name.as_deref().unwrap_or("PC"))
            });
        return match result {
            Ok(()) => {
                println!("Paired with {address}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("megalink: {err}");
                ExitCode::FAILURE
            }
        };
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
    let mut restore = None;
    if auto {
        let (address, peer) = match WirelessTarget::saved() {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("megalink: {e}");
                return ExitCode::FAILURE;
            }
        };
        if !steps
            .iter()
            .any(|s| s.starts_with("call:wifi:") && s != "call:wifi:get")
        {
            restore = Some(address.clone());
        }
        wifi = Some(address);
        ble = Some(peer);
    }
    let dual = wifi.is_some() && ble.is_some();
    let connection = if let Some(target) = WirelessTarget::new(wifi, ble) {
        target.connect("megalink-cli")
    } else {
        Link::open(serial, connect, "megalink-cli")
    };
    let mut link = match connection {
        Ok(l) => l,
        Err(e) => {
            eprintln!("megalink: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut on_ble = link.is_ble();
    if dual && on_ble {
        eprintln!("megalink: Wi-Fi unavailable, using BLE");
    }
    let keys = steps.iter().any(|s| {
        ["key:", "down:", "up:", "long:", "type:"]
            .iter()
            .any(|p| s.starts_with(p))
    });
    if keys && let Err(e) = step(&mut link, "wake") {
        eprintln!("megalink: wake: {e}");
        return ExitCode::FAILURE;
    }
    let mut held = std::collections::HashSet::new();
    if let Some(address) = &restore {
        link.maintain_wifi(address, false);
    }
    for s in &steps {
        let result = if let (Some(address), Some(delay), true) =
            (&restore, s.strip_prefix("wait:"), held.is_empty())
        {
            ms(delay).map(|duration| {
                let start = Instant::now();
                while start.elapsed() < duration {
                    let remaining = duration.saturating_sub(start.elapsed());
                    if !link.is_ble() {
                        std::thread::sleep(remaining);
                        break;
                    }
                    std::thread::sleep(remaining.min(Duration::from_millis(100)));
                    link.maintain_wifi(address, false);
                }
            })
        } else {
            step(&mut link, s)
        };
        if let Err(e) = result {
            eprintln!("megalink: {}: {e}", s.split(':').next().unwrap_or_default());
            return ExitCode::FAILURE;
        }
        if let Some(key) = s.strip_prefix("down:") {
            held.insert(key);
        }
        if let Some(key) = s.strip_prefix("up:") {
            held.remove(key);
        }
        if held.is_empty()
            && let Some(address) = &restore
        {
            link.maintain_wifi(address, false);
        }
        if dual && link.is_ble() != on_ble {
            on_ble = link.is_ble();
            eprintln!(
                "megalink: resumed over {}",
                if on_ble { "BLE" } else { "Wi-Fi" }
            );
        }
    }
    ExitCode::SUCCESS
}

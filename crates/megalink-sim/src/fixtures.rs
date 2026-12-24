use prost::Message;
use pupin_engine::api::files::{Answer, Names};
use pupin_engine::api::{bluetooth as bt, display, ir, nfc, power, sound, subghz as sub, wifi};
use pupin_engine::{Engine, FailureCode, Host, Outcome, Refusal, Ringer, Wake};
use std::io;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub struct Engines {
    stop: Ringer,
    thread: Option<JoinHandle<()>>,
}

impl Engines {
    pub fn start(dir: &Path) -> io::Result<Self> {
        let wake = Wake::new()?;
        let stop = wake.ringer()?;
        let dir = dir.to_path_buf();
        let (started, ready) = std::sync::mpsc::sync_channel(0);
        let thread = thread::spawn(move || {
            let mut host = Host::new();
            host.set_device_uid(unsafe { libc::getuid() });
            host.stop_on_wake(wake);
            let result = setup(&mut host, &dir);
            let serving = result.is_ok();
            if started.send(result).is_err() {
                return;
            }
            if serving && let Err(e) = host.run() {
                eprintln!("megalink-sim engines: {e}");
            }
        });
        ready.recv().map_err(io::Error::other)??;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Engines {
    fn drop(&mut self) {
        self.stop.ring();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Complete<S> = fn(&mut S) -> Vec<Vec<u8>>;

struct Fixture<S> {
    name: &'static str,
    state: S,
    control: fn(&[u8]) -> bool,
    apply: fn(&mut S, &[u8]) -> Result<Outcome, Refusal>,
    finish: Option<Complete<S>>,
    at: Option<Instant>,
}

impl<S> Fixture<S> {
    fn new(
        name: &'static str,
        state: S,
        control: fn(&[u8]) -> bool,
        apply: fn(&mut S, &[u8]) -> Result<Outcome, Refusal>,
    ) -> Self {
        Self {
            name,
            state,
            control,
            apply,
            finish: None,
            at: None,
        }
    }

    fn timed(mut self, finish: fn(&mut S) -> Vec<Vec<u8>>) -> Self {
        self.finish = Some(finish);
        self
    }
}

impl<S> Engine for Fixture<S> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        (self.control)(call)
    }

    fn handle(&mut self, call: &[u8], now: Instant) -> Result<Outcome, Refusal> {
        let outcome = (self.apply)(&mut self.state, call)?;
        if self.finish.is_some() && !outcome.events.is_empty() {
            self.at = Some(now + Duration::from_millis(450));
        }
        Ok(outcome)
    }

    fn deadline(&self) -> Option<Instant> {
        self.at
    }

    fn ready(&mut self, now: Instant) -> Vec<Vec<u8>> {
        if self.at.is_some_and(|at| now >= at) {
            self.at = None;
            if let Some(finish) = self.finish {
                return finish(&mut self.state);
            }
        }
        Vec::new()
    }

    fn busy(&self) -> bool {
        self.at.is_some()
    }
}

fn setup(host: &mut Host, dir: &Path) -> io::Result<()> {
    let engines: Vec<Box<dyn Engine>> = vec![
        Box::new(Fixture::new(power::NAME, (), power::needs_control, battery)),
        Box::new(Fixture::new(
            display::NAME,
            display::State {
                brightness: 75,
                screen_off_s: 0,
                theme: "Console".into(),
                themes: pupin_gfx::THEMES
                    .iter()
                    .map(|theme| theme.name.into())
                    .collect(),
                ..display::State::default()
            },
            display::needs_control,
            screen,
        )),
        Box::new(Fixture::new(
            sound::NAME,
            sound::State {
                available: true,
                volume: 50,
                output: "Simulated speaker".into(),
                ..sound::State::default()
            },
            sound::needs_control,
            audio,
        )),
        Box::new(
            Fixture::new(
                wifi::NAME,
                wifi::State {
                    present: true,
                    radio: true,
                    ready: true,
                    device: "sim0".into(),
                    ..wifi::State::default()
                },
                wifi::needs_control,
                wireless,
            )
            .timed(wifi_done),
        ),
        Box::new(
            Fixture::new(
                bt::NAME,
                bt::State {
                    present: true,
                    radio: true,
                    name: "pupin simulator".into(),
                    ..bt::State::default()
                },
                bt::needs_control,
                bluetooth,
            )
            .timed(bt_done),
        ),
        Box::new(
            Fixture::new(ir::NAME, ir::State::default(), ir::needs_control, infrared)
                .timed(ir_done),
        ),
        Box::new(
            Fixture::new(nfc::NAME, NfcFixture::default(), nfc::needs_control, tags)
                .timed(nfc_done),
        ),
        Box::new(
            Fixture::new(
                sub::NAME,
                sub::State {
                    region: "EU".into(),
                    settings: Some(Box::new(sub::Settings {
                        khz: 433_920,
                        preset: "AM650".into(),
                        region: "EU".into(),
                        tx_power: 10,
                        keep_raw: false,
                        ..Default::default()
                    })),
                    ..sub::State::default()
                },
                sub::needs_control,
                subghz,
            )
            .timed(subghz_done),
        ),
    ];
    for engine in engines {
        host.serve(
            UnixListener::bind(pupin_engine::socket_in(dir, engine.name()))?,
            engine,
        )?;
    }
    Ok(())
}

fn unsupported() -> Refusal {
    Refusal::new(
        FailureCode::Unsupported,
        "operation unavailable on the simulator",
    )
}

fn change(reply: Vec<u8>, event: Vec<u8>, changed: bool) -> Outcome {
    Outcome {
        reply,
        events: changed.then_some(event).into_iter().collect(),
    }
}

fn names(name: &str) -> Option<Answer> {
    Some(Answer::Names(Names {
        names: vec![name.into()],
    }))
}

fn battery(_: &mut (), call: &[u8]) -> Result<Outcome, Refusal> {
    if !matches!(power::decode(call), Some(power::Op::Get(_))) {
        return Err(unsupported());
    }
    let state = power::State {
        battery: Some(power::Battery {
            pct: 83,
            status: "Discharging".into(),
            voltage_mv: Some(3980),
            ..power::Battery::default()
        }),
        ..power::State::default()
    };
    Ok(Outcome::reply(state.encode_to_vec()))
}

fn screen(state: &mut display::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use display::Op;
    let before = state.clone();
    match display::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::SetBrightness(r)) => state.brightness = r.pct.clamp(10, 100),
        Some(Op::SetTheme(r)) => state.theme = r.name,
        Some(Op::SetScreenOff(r)) => state.screen_off_s = r.seconds,
        Some(Op::SetLight(r)) => state.light = r.light,
        None => return Err(unsupported()),
    }
    Ok(change(
        state.encode_to_vec(),
        state.encode_to_vec(),
        *state != before,
    ))
}

fn audio(state: &mut sound::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use sound::Op;
    let before = state.clone();
    match sound::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::SetVolume(r)) => state.volume = r.pct.min(100),
        Some(Op::Step(r)) => {
            state.volume = if r.up {
                (state.volume + 5).min(100)
            } else {
                state.volume.saturating_sub(5)
            }
        }
        Some(Op::SetMute(r)) => {
            state.muted = match r.mode() {
                sound::Mute::On => true,
                sound::Mute::Off => false,
                sound::Mute::Toggle => !state.muted,
            }
        }
        None => return Err(unsupported()),
    }
    Ok(change(
        state.encode_to_vec(),
        sound::event(sound::Happened::State(state.clone())),
        *state != before,
    ))
}

fn wireless(state: &mut wifi::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use wifi::Op;
    let before = state.clone();
    match wifi::decode(call) {
        Some(Op::Get(_) | Op::Refresh(_)) => {}
        Some(Op::Scan(_)) if state.radio => state.job = wifi::Job::Scanning as i32,
        Some(Op::SetRadio(r)) => {
            state.radio = r.on;
            state.ready = r.on;
            state.job = wifi::Job::None as i32;
            if !r.on {
                state.aps.clear();
                state.networks.clear();
                state.connected.clear();
            }
        }
        Some(Op::SetIdleOff(r)) => state.idle_off_s = r.seconds,
        _ => return Err(unsupported()),
    }
    Ok(change(
        state.encode_to_vec(),
        wifi::event(wifi::Happened::State(state.clone())),
        *state != before,
    ))
}

fn wifi_done(state: &mut wifi::State) -> Vec<Vec<u8>> {
    if state.job() != wifi::Job::Scanning {
        return Vec::new();
    }
    state.job = wifi::Job::None as i32;
    state.aps = [
        ("Lab Wi-Fi", 6, 2437, 81, "WPA2 WPA3"),
        ("Guest Wi-Fi", 11, 2462, 52, ""),
    ]
    .into_iter()
    .enumerate()
    .map(
        |(i, (ssid, channel, freq_mhz, signal, security))| wifi::Ap {
            bssid: format!("02:00:00:00:00:{i:02X}"),
            ssid: ssid.into(),
            channel,
            freq_mhz,
            signal,
            security: security.into(),
            width_mhz: 20,
            active: false,
        },
    )
    .collect();
    state.networks = state
        .aps
        .iter()
        .map(|ap| wifi::Network {
            ssid: ap.ssid.clone(),
            signal: ap.signal,
            secure: !ap.security.is_empty(),
            ..wifi::Network::default()
        })
        .collect();
    vec![
        wifi::event(wifi::Happened::State(state.clone())),
        wifi::event(wifi::Happened::Done(wifi::Done {
            job: wifi::Job::Scanning as i32,
            ..wifi::Done::default()
        })),
    ]
}

fn bluetooth(state: &mut bt::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use bt::Op;
    let before = state.clone();
    let mut events = Vec::new();
    match bt::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::Scan(_)) if state.radio => {
            state.scanning = true;
            state.job = bt::Job::Scanning as i32;
        }
        Some(Op::Watch(watch)) if state.radio => {
            let tracker = bt::Tracker {
                id: "02:00:00:00:00:02".into(),
                address: "02:00:00:00:00:02".into(),
                name: "Sample tracker".into(),
                kind: bt::TrackerKind::FindMy as i32,
                separated: Some(true),
                rssi: -48,
                ..bt::Tracker::default()
            };
            if watch.locate == tracker.id {
                events.push(bt::event(bt::Happened::Signal(bt::Signal {
                    id: tracker.id.clone(),
                    address: tracker.address.clone(),
                    rssi: tracker.rssi,
                })));
            }
            state.trackers = vec![tracker];
            state.watch_secs_left = if watch.seconds == 0 {
                bt::WATCH_SECS
            } else {
                watch.seconds
            };
            state.job = bt::Job::Watching as i32;
        }
        Some(Op::SetRadio(r)) => {
            state.radio = r.on;
            if !r.on {
                state.scanning = false;
                state.watch_secs_left = 0;
                state.job = bt::Job::None as i32;
            }
        }
        Some(Op::StopScan(_)) => {
            state.scanning = false;
            state.watch_secs_left = 0;
            state.job = bt::Job::None as i32;
        }
        _ => return Err(unsupported()),
    }
    let mut out = change(
        state.encode_to_vec(),
        bt::event(bt::Happened::State(state.clone())),
        *state != before,
    );
    out.events.append(&mut events);
    Ok(out)
}

fn bt_done(state: &mut bt::State) -> Vec<Vec<u8>> {
    if state.job() == bt::Job::Watching {
        state.watch_secs_left = 0;
        state.job = bt::Job::None as i32;
        return vec![
            bt::event(bt::Happened::State(state.clone())),
            bt::event(bt::Happened::Done(bt::Done {
                job: bt::Job::Watching as i32,
                trackers: state.trackers.clone(),
                ..bt::Done::default()
            })),
        ];
    }
    if state.job() != bt::Job::Scanning {
        return Vec::new();
    }
    state.scanning = false;
    state.job = bt::Job::None as i32;
    state.devices = vec![bt::Device {
        name: "Lab keyboard".into(),
        address: "02:00:00:00:00:03".into(),
        icon: "input-keyboard".into(),
        rssi: Some(-41),
        ..bt::Device::default()
    }];
    vec![
        bt::event(bt::Happened::State(state.clone())),
        bt::event(bt::Happened::Done(bt::Done {
            job: bt::Job::Scanning as i32,
            ..bt::Done::default()
        })),
    ]
}

fn infrared(state: &mut ir::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use ir::Op;
    let before = state.clone();
    let mut answer = None;
    match ir::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::List(_)) => answer = names("Sample TV"),
        Some(Op::Buttons(r)) if r.remote == "Sample TV" => {
            let reply = ir::Reply {
                state: Some(state.clone()),
                remote: Some(ir::Remote {
                    name: r.remote,
                    buttons: vec![ir::Button {
                        name: "Power".into(),
                        signal: "NEC 04/08".into(),
                        sendable: true,
                    }],
                }),
                ..ir::Reply::default()
            };
            return Ok(Outcome::reply(reply.encode_to_vec()));
        }
        Some(Op::Learn(_)) => state.job = ir::Job::Learning as i32,
        Some(Op::Stop(_)) => state.job = ir::Job::None as i32,
        _ => return Err(unsupported()),
    }
    Ok(change(
        ir::reply(state.clone(), answer),
        ir::event(ir::Happened::State(state.clone())),
        *state != before,
    ))
}

fn ir_done(state: &mut ir::State) -> Vec<Vec<u8>> {
    if state.job() != ir::Job::Learning {
        return Vec::new();
    }
    state.job = ir::Job::None as i32;
    state.learned = "NEC 04/08".into();
    state.sendable = true;
    vec![
        ir::event(ir::Happened::State(state.clone())),
        ir::event(ir::Happened::Done(ir::Done {
            job: ir::Job::Learning as i32,
            summary: state.learned.clone(),
            error: String::new(),
        })),
    ]
}

#[derive(Default)]
struct NfcFixture {
    state: nfc::State,
    scan: nfc::Technology,
    watch_removal: bool,
    saved: std::collections::BTreeMap<String, nfc::Tag>,
}

fn tags(fixture: &mut NfcFixture, call: &[u8]) -> Result<Outcome, Refusal> {
    use nfc::Op;
    let state = &mut fixture.state;
    let before = state.clone();
    let mut answer = None;
    match nfc::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::Show(r)) => {
            let tag = if r.name.is_empty() {
                state
                    .tag
                    .clone()
                    .ok_or_else(|| Refusal::new(FailureCode::NotFound, "no tag read"))?
            } else if r.name == "Sample tag" {
                sample_tag()
            } else {
                fixture.saved.get(&r.name).cloned()
                    .ok_or_else(|| Refusal::new(FailureCode::NotFound, "no saved tag"))?
            };
            let identification = match tag.kind.as_str() {
                "NFC-B" => Some(nfc::Identification {
                    application_data: vec![0x01, 0x02, 0x03, 0x04],
                    protocol_info: vec![0x00, 0x71, 0x81],
                    ..nfc::Identification::default()
                }),
                "NFC-F" => Some(nfc::Identification { pmm: vec![0x01, 0x21, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77], ..nfc::Identification::default() }),
                "NFC-V" => Some(nfc::Identification { dsfid: Some(0), ..nfc::Identification::default() }),
                _ => None,
            };
            if identification.is_some() {
                let details = nfc::TagDetails { tag: Some(tag), identification, ..nfc::TagDetails::default() };
                return Ok(Outcome::reply(nfc::details_reply(state.clone(), None, details)));
            }
            let details = nfc::TagDetails {
                tag: Some(tag),
                can_save: r.name.is_empty(),
                saved_as: fixture.saved.iter().find(|(_, saved)| state.tag.as_ref() == Some(*saved))
                    .filter(|_| r.name.is_empty()).map_or_else(String::new, |(name, _)| name.clone()),
                memory_unit: "Pages".into(),
                originality: nfc::Originality::Verified as i32,
                memory: vec![nfc::MemoryRow {
                    index: 4,
                    data: "03 11 D1 01".into(),
                }],
                records: vec![nfc::NdefRecord {
                    label: "URI".into(),
                    kind: "URI".into(),
                    bytes: 17,
                    content: "https://example.test/".into(),
                }],
                ..nfc::TagDetails::default()
            };
            return Ok(Outcome::reply(nfc::details_reply(
                state.clone(),
                None,
                details,
            )));
        }

        Some(Op::List(_)) => answer = Some(Answer::Names(Names {
            names: std::iter::once("Sample tag".into()).chain(fixture.saved.keys().cloned()).collect(),
        })),
        Some(Op::Figures(_)) => {
            return Ok(Outcome::reply(nfc::figure_reply(state.clone(), Vec::new())));
        }
        Some(Op::Read(read)) => {
            fixture.scan = read.technology();
            fixture.watch_removal = read.watch_removal;
            state.tag = None;
            state.job = nfc::Job::Reading as i32;
        }
        Some(Op::Save(save)) => {
            let tag = state.tag.as_ref().filter(|tag| tag.kind == "NTAG215")
                .ok_or_else(|| Refusal::bad_request("no NFC-A capture"))?;
            let stem = if save.name.is_empty() { "Scan" } else { &save.name };
            let mut name = stem.to_string();
            let mut suffix = 2;
            while name == "Sample tag" || fixture.saved.contains_key(&name) {
                name = format!("{stem}-{suffix}");
                suffix += 1;
            }
            fixture.saved.insert(name.clone(), tag.clone());
            answer = Some(Answer::Saved(name));
        }
        Some(Op::Rename(rename)) => {
            if rename.to == "Sample tag" || fixture.saved.contains_key(&rename.to) {
                return Err(Refusal::bad_request("a tag with that name already exists"));
            }
            let tag = fixture.saved.remove(&rename.name)
                .ok_or_else(|| Refusal::new(FailureCode::NotFound, "no saved tag"))?;
            fixture.saved.insert(rename.to, tag);
        }
        Some(Op::Stop(_)) => state.job = nfc::Job::None as i32,
        _ => return Err(unsupported()),
    }
    Ok(change(
        nfc::reply(state.clone(), answer),
        nfc::event(nfc::Happened::State(state.clone())),
        *state != before,
    ))
}

fn sample_tag() -> nfc::Tag {
    nfc::Tag {
        kind: "NTAG215".into(),
        uid: "04 01 02 03 04 05 06".into(),
        memory: 504,
        ndef: "https://example.test/".into(),
        ..nfc::Tag::default()
    }
}

fn nfc_done(fixture: &mut NfcFixture) -> Vec<Vec<u8>> {
    use nfc::Technology;
    let state = &mut fixture.state;
    if state.job() != nfc::Job::Reading {
        return Vec::new();
    }
    if !fixture.watch_removal {
        state.job = nfc::Job::None as i32;
    }
    let (technology, tag) = match std::env::var("MEGALINK_SIM_NFC").as_deref() {
        Ok("b") => (Technology::B, identified_tag("NFC-B", "10 20 30 40")),
        Ok("f") => (Technology::F, identified_tag("NFC-F", "01 02 03 04 05 06 07 08")),
        Ok("v") => (Technology::V, identified_tag("NFC-V", "E0 04 01 00 12 34 56 78")),
        _ => (Technology::A, sample_tag()),
    };
    let found = matches!(fixture.scan, Technology::Auto) || fixture.scan == technology;
    state.tag = found.then_some(tag);
    state.problem = if found { String::new() } else { "no tag".into() };
    let mut events = vec![nfc::event(nfc::Happened::State(state.clone()))];
    if !fixture.watch_removal {
        events.push(nfc::event(nfc::Happened::Done(nfc::Done {
            job: nfc::Job::Reading as i32,
            error: state.problem.clone(),
            ..nfc::Done::default()
        })));
    }
    events
}

fn identified_tag(kind: &str, uid: &str) -> nfc::Tag {
    nfc::Tag { kind: kind.into(), uid: uid.into(), ..nfc::Tag::default() }
}

fn subghz(state: &mut sub::State, call: &[u8]) -> Result<Outcome, Refusal> {
    use sub::Op;
    let before = state.clone();
    let mut answer = None;
    match sub::decode(call) {
        Some(Op::Get(_)) => {}
        Some(Op::List(r)) => {
            answer = if r.remotes {
                names("Sample remote")
            } else {
                names("Sample signal")
            }
        }
        Some(Op::Set(r)) => {
            let settings = state.settings.get_or_insert_default();
            if let Some(filter) = r.protocol {
                settings.protocol = sub::filter_name(&filter).ok_or_else(unsupported)?.into();
            }
            if let Some(floor) = r.minimum_dbm {
                settings.minimum_dbm = floor;
            }
            if let Some(keep) = r.keep_raw {
                settings.keep_raw = keep;
            }
            if let Some(khz) = r.khz {
                settings.khz = khz;
            }
            if let Some(preset) = r.preset {
                settings.preset = preset;
            }
            if let Some(power) = r.tx_power {
                settings.tx_power = power;
            }
            if let Some(region) = r.region {
                state.region.clone_from(&region);
                settings.region = region;
            }
        }
        Some(Op::Scan(r)) if r.renew_job != 0 => {
            if state.job() != sub::Job::Scanning || r.renew_job != state.job_id {
                return Err(Refusal::bad_request("Scan ended"));
            }
        }
        Some(Op::Scan(mut r)) => {
            if state.job() != sub::Job::None {
                return Err(Refusal::new(FailureCode::Busy, "Radio busy"));
            }
            if let Some(settings) = &state.settings {
                if r.khz == 0 {
                    r.khz = settings.khz;
                }
                if !r.fixed {
                    if r.protocol.is_empty() {
                        r.protocol.clone_from(&settings.protocol);
                    }
                    if r.minimum_dbm.is_none() && settings.minimum_dbm != 0 {
                        r.minimum_dbm = Some(settings.minimum_dbm);
                    }
                }
                r.keep_raw |= settings.keep_raw || r.protocol == "RAW";
            }
            r.group |= r.background && !r.ungrouped;
            state.sweep = !r.fixed;
            state.scan_stats = Some(Box::new(sub::ScanStats {
                background: r.background,
                group: r.group,
                ..Default::default()
            }));
            state.active_scan = Some(Box::new(r.clone()));
            state.job = sub::Job::Scanning as i32;
            state.job_id += 1;
            state.khz = if r.khz == 0 { 433_920 } else { r.khz };
            state.preset = "AM650".into();
            state.heard = vec![sub::Heard {
                id: state.job_id,
                proto: "Princeton".into(),
                khz: state.khz,
                key: "0xABCDEF".into(),
                dbm: Some(-54),
                count: 1,
                ..sub::Heard::default()
            }];
            if (!r.protocol.is_empty() && r.protocol != "Princeton")
                || r.minimum_dbm.is_some_and(|v| v > -54)
            {
                state.heard.clear();
            }
        }
        Some(Op::Stop(r)) if r.job_id == 0 || r.job_id == state.job_id => {
            state.active_scan = None;
            state.job = sub::Job::None as i32
        }
        _ => return Err(unsupported()),
    }
    Ok(change(
        sub::reply(state.clone(), answer),
        sub::event(sub::Happened::State(state.clone())),
        *state != before,
    ))
}

fn subghz_done(state: &mut sub::State) -> Vec<Vec<u8>> {
    if state.job() != sub::Job::Scanning || state.active_scan.as_ref().is_some_and(|s| s.background)
    {
        return Vec::new();
    }
    state.active_scan = None;
    state.job = sub::Job::None as i32;
    vec![
        sub::event(sub::Happened::State(state.clone())),
        sub::event(sub::Happened::Done(sub::Done {
            job: sub::Job::Scanning as i32,
            summary: "1 heard".into(),
            error: String::new(),
        })),
    ]
}

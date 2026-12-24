use crate::api::test::{self, Event, Get, Job, Op, Ping, Reply, Set};
use crate::test_engine::TestEngine;
use crate::{CallError, Client, Engine, Host, Outcome, Refusal};
use megalink_proto::FailureCode;
use prost::Message;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(3);
const NOBODY: u32 = u32::MAX;

struct Setup {
    grace: Duration,
    device_uid: u32,
    control_idle: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Setup { grace: Duration::from_millis(300), device_uid: NOBODY, control_idle: Duration::from_secs(30) }
    }
}

fn start(tag: &str, setup: Setup, engine: Box<dyn Engine + Send>) -> (PathBuf, JoinHandle<()>) {
    let dir = std::env::temp_dir().join(format!("pupin-engine-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let handle = std::thread::spawn(move || {
        let mut host = Host::new();
        host.set_device_uid(setup.device_uid);
        host.set_control_idle(setup.control_idle);
        host.exit_when_idle(setup.grace);
        host.serve(listener, engine).unwrap();
        host.run().unwrap();
    });
    (path, handle)
}

fn start_test(tag: &str, setup: Setup) -> (PathBuf, JoinHandle<()>) {
    start(tag, setup, Box::new(TestEngine::default()))
}

fn value(reply: &[u8]) -> u32 {
    Reply::decode(reply).unwrap().value
}

fn ping() -> Vec<u8> {
    test::call(Op::Ping(Ping {}))
}

fn get() -> Vec<u8> {
    test::call(Op::Get(Get {}))
}

fn set(v: u32) -> Vec<u8> {
    test::call(Op::Set(Set { value: v }))
}

fn job(ms: u32) -> Vec<u8> {
    test::call(Op::Job(Job { ms }))
}

fn refused(result: Result<Vec<u8>, CallError>) -> FailureCode {
    match result {
        Err(CallError::Refused(code, _)) => code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn calls_control_and_events() {
    let (path, host) = start_test("calls", Setup::default());
    let mut a = Client::at(&path).unwrap();
    let mut b = Client::at(&path).unwrap();
    b.watch("test", WAIT).unwrap();

    let pong = a.call("test", ping(), false, WAIT).unwrap();
    assert_eq!(Reply::decode(pong.as_slice()).unwrap().pong, "pong");
    assert_eq!(value(&a.call("test", set(7), true, WAIT).unwrap()), 7);

    let event = b.next_event(WAIT).unwrap().expect("watchers hear about changes");
    assert_eq!(Event::decode(event.data.as_slice()).unwrap().value, 7);

    assert_eq!(refused(b.call("test", set(9), true, WAIT)), FailureCode::Busy, "a second client must not take control");
    assert_eq!(value(&b.call("test", get(), false, WAIT).unwrap()), 7, "reading needs no control");
    assert_eq!(refused(a.call("radio", ping(), false, WAIT)), FailureCode::NotFound, "calls must name the engine on this socket");

    drop(a);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(value(&b.call("test", set(9), true, WAIT).unwrap()), 9, "control is free once its holder left");
    drop(b);
    host.join().unwrap();
}

#[test]
fn a_call_that_changes_something_needs_the_control_flag() {
    let (path, host) = start_test("flag", Setup::default());
    let mut a = Client::at(&path).unwrap();
    let mut b = Client::at(&path).unwrap();
    a.call("test", set(1), true, WAIT).unwrap();
    assert_eq!(refused(b.call("test", set(2), false, WAIT)), FailureCode::BadRequest);
    assert_eq!(value(&a.call("test", get(), false, WAIT).unwrap()), 1);
    drop((a, b));
    host.join().unwrap();
}

#[test]
fn the_device_ui_always_takes_control() {
    // SAFETY: getuid cannot fail.
    let me = unsafe { libc::getuid() };
    let (path, host) = start_test("device", Setup { device_uid: me, ..Setup::default() });
    let mut a = Client::at(&path).unwrap();
    let mut b = Client::at(&path).unwrap();
    a.call("test", set(1), true, WAIT).unwrap();
    assert_eq!(value(&b.call("test", set(2), true, WAIT).unwrap()), 2);
    drop((a, b));
    host.join().unwrap();
}

#[test]
fn control_expires_when_its_holder_goes_quiet() {
    let (path, host) = start_test("expiry", Setup { control_idle: Duration::from_millis(150), ..Setup::default() });
    let mut a = Client::at(&path).unwrap();
    let mut b = Client::at(&path).unwrap();
    a.call("test", set(1), true, WAIT).unwrap();
    assert_eq!(refused(b.call("test", set(2), true, WAIT)), FailureCode::Busy);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(value(&b.call("test", set(2), true, WAIT).unwrap()), 2);
    assert_eq!(refused(a.call("test", set(3), true, WAIT)), FailureCode::Busy, "the old holder lost it");
    drop((a, b));
    host.join().unwrap();
}

#[test]
fn the_host_exits_after_the_idle_grace() {
    let (path, host) = start_test("idle", Setup { grace: Duration::from_millis(200), ..Setup::default() });
    let mut a = Client::at(&path).unwrap();
    a.call("test", ping(), false, WAIT).unwrap();
    let left = Instant::now();
    drop(a);
    host.join().unwrap();
    assert!(left.elapsed() >= Duration::from_millis(150), "not before the grace: {:?}", left.elapsed());
}

#[test]
fn sigterm_ends_the_host_and_drops_its_engines() {
    let dir = std::env::temp_dir().join(format!("pupin-engine-sigterm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let host = std::thread::spawn(move || {
        let mut host = Host::new();
        host.stop_on_signals().unwrap();
        host.serve(listener, Box::new(TestEngine::default())).unwrap();
        host.run().unwrap();
    });
    let mut a = Client::at(&path).unwrap();
    a.call("test", ping(), false, WAIT).unwrap();
    // SAFETY: the host's handler is installed, so the signal only rings its eventfd.
    unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
    host.join().unwrap();
}

/// The test engine, counting how often the host wakes it.
struct Counted {
    inner: TestEngine,
    ready_calls: Arc<AtomicUsize>,
}

impl Engine for Counted {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn needs_control(&self, call: &[u8]) -> bool {
        self.inner.needs_control(call)
    }

    fn handle(&mut self, call: &[u8], now: Instant) -> Result<Outcome, Refusal> {
        self.inner.handle(call, now)
    }

    fn deadline(&self) -> Option<Instant> {
        self.inner.deadline()
    }

    fn ready(&mut self, now: Instant) -> Vec<Vec<u8>> {
        self.ready_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.ready(now)
    }

    fn busy(&self) -> bool {
        self.inner.busy()
    }
}

#[test]
fn a_running_job_keeps_the_host_up_without_spinning() {
    let ready_calls = Arc::new(AtomicUsize::new(0));
    let engine = Counted { inner: TestEngine::default(), ready_calls: ready_calls.clone() };
    let (path, host) = start("busy", Setup { grace: Duration::from_millis(50), ..Setup::default() }, Box::new(engine));
    let mut a = Client::at(&path).unwrap();
    let started = Instant::now();
    a.call("test", job(400), true, WAIT).unwrap();
    drop(a);
    host.join().unwrap();
    assert!(started.elapsed() >= Duration::from_millis(400), "exited during the job: {:?}", started.elapsed());
    assert!(ready_calls.load(Ordering::SeqCst) <= 3, "woke {} times for one deadline", ready_calls.load(Ordering::SeqCst));
}

#[test]
fn watchers_hear_when_a_job_finishes() {
    let (path, host) = start_test("job", Setup::default());
    let mut a = Client::at(&path).unwrap();
    a.watch("test", WAIT).unwrap();
    a.call("test", job(50), true, WAIT).unwrap();
    let event = a.next_event(WAIT).unwrap().expect("the job ends");
    assert!(Event::decode(event.data.as_slice()).unwrap().job_done);
    drop(a);
    host.join().unwrap();
}

/// An engine whose events come from its own fd, which it opens only while watched.
struct Piped {
    source: UnixStream,
    watched: Arc<AtomicBool>,
}

impl Engine for Piped {
    fn name(&self) -> &'static str {
        "piped"
    }

    fn needs_control(&self, _: &[u8]) -> bool {
        false
    }

    fn handle(&mut self, _: &[u8], _: Instant) -> Result<Outcome, Refusal> {
        Ok(Outcome::default())
    }

    fn fds(&self) -> Vec<RawFd> {
        vec![self.source.as_raw_fd()]
    }

    fn watched(&mut self, anyone: bool) {
        self.watched.store(anyone, Ordering::SeqCst);
    }

    fn ready(&mut self, _: Instant) -> Vec<Vec<u8>> {
        let mut buf = [0u8; 64];
        match self.source.read(&mut buf) {
            Ok(n) if n > 0 => vec![buf[..n].to_vec()],
            _ => Vec::new(),
        }
    }
}

#[test]
fn engine_fds_feed_watchers_and_watching_is_reported() {
    let (source, mut feed) = UnixStream::pair().unwrap();
    source.set_nonblocking(true).unwrap();
    let watched = Arc::new(AtomicBool::new(false));
    let engine = Piped { source, watched: watched.clone() };
    let (path, host) = start("fds", Setup::default(), Box::new(engine));

    let mut a = Client::at(&path).unwrap();
    a.watch("piped", WAIT).unwrap();
    assert!(watched.load(Ordering::SeqCst));
    std::io::Write::write_all(&mut feed, b"plugged").unwrap();
    assert_eq!(a.next_event(WAIT).unwrap().expect("an event from the fd").data, b"plugged");

    drop(a);
    host.join().unwrap();
    assert!(!watched.load(Ordering::SeqCst), "the last watcher left");
}

#[test]
fn the_text_form_round_trips() {
    let api = crate::api::text("test").unwrap();
    let data = api.parse("set 5").unwrap();
    assert_eq!(data, set(5));
    assert!(api.needs_control(&data));
    assert!(!api.needs_control(&api.parse("ping").unwrap()));
    assert!(api.parse("set x").is_err() && api.parse("dance").is_err());
    assert_eq!(api.reply(&Reply { pong: String::new(), value: 5 }.encode_to_vec()), "value 5");
    assert_eq!(api.event(&Event { value: 5, job_done: false }.encode_to_vec()), "changed 5");
    assert_eq!(api.event(&Event { value: 5, job_done: true }.encode_to_vec()), "job done");
}

#[test]
fn events_can_be_taken_without_waiting() {
    let (path, host) = start_test("now", Setup::default());
    let mut a = Client::at(&path).unwrap();
    a.watch("test", WAIT).unwrap();
    assert!(a.events_now().unwrap().is_empty());
    a.call("test", set(3), true, WAIT).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let events = a.events_now().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(Event::decode(events[0].data.as_slice()).unwrap().value, 3);
    drop(a);
    host.join().unwrap();
}

#[test]
fn the_power_text_form_round_trips() {
    use crate::api::power::{self, Battery, Happened, Shutdown, State};
    let api = crate::api::text("power").unwrap();
    assert!(!api.needs_control(&api.parse("get").unwrap()));
    assert!(api.needs_control(&api.parse("off").unwrap()) && api.needs_control(&api.parse("reboot").unwrap()));
    assert!(api.parse("explode").is_err());
    let battery = Battery { pct: 14, status: "Discharging".into(), voltage_mv: Some(3612), current_ma: Some(-210), temp_c10: Some(312), cycles: Some(7), supply_online: false };
    let state = State { battery: Some(battery), low: true, empty: false, shutdown: Shutdown::PowerOff as i32 };
    assert_eq!(api.reply(&state.encode_to_vec()), "14%, Discharging, 3.61 V, -210 mA, 31.2 C, 7 cycles, LOW, powering off");
    assert_eq!(api.event(&power::event(Happened::ShutdownFailed("denied".into()))), "shutdown failed: denied");
    let frozen = Battery { pct: 50, status: "Full".into(), voltage_mv: None, current_ma: None, temp_c10: Some(-5), cycles: None, supply_online: false };
    assert_eq!(api.reply(&State { battery: Some(frozen), ..State::default() }.encode_to_vec()), "50%, Full, -0.5 C");
}

#[test]
fn the_display_text_form_round_trips() {
    use crate::api::display::{Light, State};
    let api = crate::api::text("display").unwrap();
    assert!(!api.needs_control(&api.parse("get").unwrap()));
    for words in ["brightness 40", "screen-off 0", "theme Instrument", "light dim"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    assert!(api.parse("light blink").is_err() && api.parse("brightness lots").is_err());
    let state = State { brightness: 60, screen_off_s: 0, theme: "Console".into(), light: Light::Dim as i32, themes: vec!["Instrument".into(), "Console".into()] };
    assert_eq!(api.reply(&state.encode_to_vec()), "brightness 60%, screen off after never, theme Console, light dim (themes: Instrument, Console)");
}

#[test]
fn the_wifi_text_form_round_trips_and_waits_for_jobs() {
    use crate::api::wifi::{self, Done, Happened, Job, Network, Op, State};
    let api = crate::api::text("wifi").unwrap();
    for words in ["get", "refresh"] {
        assert!(!api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    for words in ["scan", "radio off", "connect home", "forget home", "idle-off 600", "reset"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    let connect = api.parse(r#"connect "Cafe Free" "pass word 1""#).unwrap();
    assert!(matches!(wifi::decode(&connect), Some(Op::Connect(c)) if c.ssid == "Cafe Free" && c.password.as_deref() == Some("pass word 1")));
    assert!(api.parse(r#"connect "Cafe"#).is_err() && api.parse("idle-off soon").is_err() && api.parse("radio maybe").is_err());
    assert!(wifi::password_ok("12345678", false) && !wifi::password_ok("1234567", false) && !wifi::password_ok(&"x".repeat(64), false));
    assert!(wifi::password_ok(&"ab".repeat(32), false) && wifi::password_ok("abcde", true) && !wifi::password_ok("abcdef", true));

    let net = |ssid: &str, active| Network { ssid: ssid.into(), signal: 70, secure: true, active, saved: active, ..Network::default() };
    let state = |job: Job| State {
        present: true,
        radio: true,
        connected: "home".into(),
        ip: "10.0.0.5".into(),
        idle_off_s: 1800,
        job: job as i32,
        networks: vec![net("home", true), net("Cafe Free", false)],
        ..State::default()
    };
    assert_eq!(api.reply(&state(Job::None).encode_to_vec()), "radio on, connected to home (10.0.0.5), idle-off 1800 s\n* home 70% secure saved\n  Cafe Free 70% secure");
    assert!(api.pending(&connect, &state(Job::Connecting).encode_to_vec()));
    assert!(!api.pending(&connect, &state(Job::None).encode_to_vec()));
    assert!(!api.pending(&api.parse("idle-off 60").unwrap(), &state(Job::Reading).encode_to_vec()));
    let done = |error: &str| wifi::event(Happened::Done(Done { job: Job::Connecting as i32, ssid: "Cafe Free".into(), error: error.into() }));
    assert_eq!(api.finished(&connect, &done("")), Some(Ok("connecting Cafe Free done".into())));
    assert_eq!(api.finished(&connect, &done("wrong password")), Some(Err("connecting Cafe Free failed: wrong password".into())));
    assert_eq!(api.finished(&connect, &wifi::event(Happened::State(state(Job::None)))), None);
    let read_done = wifi::event(Happened::Done(Done { job: Job::Reading as i32, ..Done::default() }));
    assert_eq!(api.finished(&connect, &read_done), None, "another job's Done is not the connect's");
    assert!(api.finished(&api.parse("get").unwrap(), &done("")).is_some(), "any Done leaves a fresh state for a read");
    let test = crate::api::text("test").unwrap();
    assert!(test.pending(&test.parse("job 10").unwrap(), &[]) && !test.pending(&test.parse("get").unwrap(), &[]));
}

#[test]
fn wifi_access_points_show_width_and_dbm() {
    use crate::api::wifi::{self, Ap, State};
    let api = crate::api::text("wifi").unwrap();
    let ap = |ssid: &str, width_mhz| Ap { bssid: "00:11:22:33:44:55".into(), ssid: ssid.into(), channel: 6, freq_mhz: 2437, signal: 60, security: "WPA2".into(), active: false, width_mhz };
    let state = State { present: true, radio: true, aps: vec![ap("home", 40), ap("", 0)], ..State::default() };
    assert_eq!(
        api.reply(&state.encode_to_vec()),
        "radio on, idle-off never\naccess points:\n  00:11:22:33:44:55 home ch 6 2437 MHz 40 MHz wide -70 dBm WPA2\n  00:11:22:33:44:55 (hidden) ch 6 2437 MHz -70 dBm WPA2"
    );
    assert_eq!((wifi::dbm(0), wifi::dbm(100), wifi::dbm(255)), (-100, -50, -50));
    #[derive(Clone, PartialEq, Message)]
    struct OldAp {
        #[prost(string, tag = "1")]
        bssid: String,
        #[prost(uint32, tag = "5")]
        signal: u32,
    }
    let old = Ap::decode(OldAp { bssid: "aa".into(), signal: 40 }.encode_to_vec().as_slice()).unwrap();
    assert_eq!((old.signal, old.width_mhz), (40, 0), "an AP from an older engine decodes");
}

#[test]
fn the_bluetooth_text_form_round_trips_and_waits_for_jobs() {
    use crate::api::bluetooth::{self, Device, Done, Happened, Job, Op, Prompt, PromptKind, State};
    let api = crate::api::text("bluetooth").unwrap();
    assert!(!api.needs_control(&api.parse("get").unwrap()));
    for words in ["scan", "scan 20", "stop", "radio off", "pair aa:bb:cc:dd:ee:ff", "answer yes", "connect AA:BB:CC:DD:EE:FF", "disconnect AA:BB:CC:DD:EE:FF", "forget AA:BB:CC:DD:EE:FF", "reset"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    let pair = api.parse("pair aa:bb:cc:dd:ee:ff 1234").unwrap();
    assert!(matches!(bluetooth::decode(&pair), Some(Op::Pair(p)) if p.address == "AA:BB:CC:DD:EE:FF" && p.code.as_deref() == Some("1234") && !p.confirm));
    assert!(matches!(bluetooth::decode(&api.parse("pair AA:BB:CC:DD:EE:FF yes").unwrap()), Some(Op::Pair(p)) if p.confirm));
    assert!(matches!(bluetooth::decode(&api.parse("answer 0000").unwrap()), Some(Op::Answer(a)) if a.accept && a.code == "0000"));
    assert!(api.parse("scan soon").is_err() && api.parse("radio maybe").is_err());

    let buds = Device { address: "AA:BB:CC:DD:EE:01".into(), name: "Earbuds".into(), paired: true, connected: true, rssi: Some(-50), ..Device::default() };
    let prompt = Prompt { address: "AA:BB:CC:DD:EE:02".into(), name: "Speaker".into(), kind: PromptKind::Confirm as i32, code: "731904".into() };
    let state = |job: Job, scanning| State { present: true, radio: true, address: "B8:27:EB:00:00:01".into(), name: "pupin".into(), scanning, job: job as i32, prompt: Some(prompt.clone()), devices: vec![buds.clone()], ..State::default() };
    assert_eq!(api.reply(&state(Job::None, false).encode_to_vec()), "radio on, pupin B8:27:EB:00:00:01\nSpeaker shows 731904? answer yes or no\n* AA:BB:CC:DD:EE:01 Earbuds paired -50 dBm");
    assert!(api.pending(&pair, &state(Job::Pairing, false).encode_to_vec()));
    let scan = api.parse("scan").unwrap();
    assert!(api.pending(&scan, &state(Job::None, true).encode_to_vec()) && !api.pending(&scan, &state(Job::None, false).encode_to_vec()));
    let done = |job: Job, address: &str, error: &str| bluetooth::event(Happened::Done(Done { job: job as i32, address: address.into(), error: error.into(), ..Done::default() }));
    assert_eq!(api.finished(&pair, &done(Job::Pairing, "AA:BB:CC:DD:EE:FF", "")), Some(Ok("pairing AA:BB:CC:DD:EE:FF done".into())));
    assert_eq!(api.finished(&pair, &done(Job::Pairing, "AA:BB:CC:DD:EE:FF", "wrong code")), Some(Err("pairing AA:BB:CC:DD:EE:FF failed: wrong code".into())));
    assert_eq!(api.finished(&pair, &done(Job::Connecting, "AA:BB:CC:DD:EE:FF", "")), None, "another job's Done");
    assert_eq!(api.finished(&scan, &done(Job::Scanning, "", "")), Some(Ok("scanning done".into())));
}

#[test]
fn bluetooth_watches_list_trackers_and_locate_one() {
    use crate::api::bluetooth::{self, Device, Done, Happened, Job, Op, Signal, State, Tracker, TrackerKind};
    let api = crate::api::text("bluetooth").unwrap();
    assert!(matches!(bluetooth::decode(&api.parse("trackers").unwrap()), Some(Op::Watch(w)) if w.seconds == 30 && w.locate.is_empty()));
    let locate = api.parse("locate 7a:1c:00:00:00:01 20").unwrap();
    assert!(api.needs_control(&locate));
    assert!(matches!(bluetooth::decode(&locate), Some(Op::Watch(w)) if w.seconds == 20 && w.locate == "7A:1C:00:00:00:01"));
    assert!(api.parse("trackers 51").is_err() && api.parse("trackers 0").is_err() && api.parse("locate").is_err());

    let tag = Tracker { id: "7A:1C:00:00:00:01".into(), address: "7A:1C:00:00:00:09".into(), kind: TrackerKind::AirTag as i32, separated: Some(true), rssi: -58, heard_s: 760, with_you_s: 720, warn: true, ..Tracker::default() };
    let tile = Tracker { id: "E3:90:00:00:00:02".into(), address: "E3:90:00:00:00:02".into(), kind: TrackerKind::Tile as i32, name: "Keys".into(), rssi: -77, heard_s: 40, ..Tracker::default() };
    let lines = "! AirTag 7A:1C:00:00:00:09 -58 dBm separated, with you 12 min\n  Tile \"Keys\" E3:90:00:00:00:02 -77 dBm heard 40 s";
    let watching = State { present: true, radio: true, watch_secs_left: 12, trackers: vec![tag.clone(), tile.clone()], ..State::default() };
    assert_eq!(api.reply(&watching.encode_to_vec()), format!("radio on,  , watching 12 s more\ntrackers:\n{lines}"));
    let trackers = api.parse("trackers 50").unwrap();
    assert!(api.pending(&trackers, &watching.encode_to_vec()) && !api.pending(&trackers, &State::default().encode_to_vec()));
    let longer = State { watch_secs_left: 900, ..State::default() };
    assert!(!api.pending(&trackers, &longer.encode_to_vec()), "joining an app's longer watch answers at once");
    let done = |trackers: Vec<Tracker>| bluetooth::event(Happened::Done(Done { job: Job::Watching as i32, trackers, ..Done::default() }));
    assert_eq!(api.finished(&trackers, &done(vec![tag.clone(), tile])), Some(Ok(format!("watching done\n{lines}"))));
    assert_eq!(api.finished(&trackers, &done(Vec::new())), Some(Ok("watching done\nno trackers heard".into())));
    assert_eq!(api.event(&bluetooth::event(Happened::Tracker(tag))), "warning: tracker AirTag 7A:1C:00:00:00:09 -58 dBm separated, with you 12 min");
    assert_eq!(api.event(&bluetooth::event(Happened::Signal(Signal { id: "x".into(), address: "7A:1C:00:00:00:09".into(), rssi: -61 }))), "signal 7A:1C:00:00:00:09 -61 dBm");
    assert!(TrackerKind::Tile.is_tag() && !TrackerKind::AirPods.is_tag() && !TrackerKind::None.is_tag());

    #[derive(Clone, PartialEq, Message)]
    struct OldDevice {
        #[prost(string, tag = "1")]
        address: String,
        #[prost(uint32, repeated, tag = "11")]
        manufacturers: Vec<u32>,
    }
    let old = Device::decode(OldDevice { address: "a".into(), manufacturers: vec![76] }.encode_to_vec().as_slice()).unwrap();
    assert_eq!((old.tracker(), old.separated), (TrackerKind::None, None), "a device from an older engine decodes");
}

#[test]
fn the_sound_text_form_round_trips_and_waits_for_jobs() {
    use crate::api::sound::{self, Done, Happened, Mute, Op, State};
    let api = crate::api::text("sound").unwrap();
    assert!(!api.needs_control(&api.parse("get").unwrap()));
    for words in ["volume 40", "up", "down", "mute", "mute on", "mute off"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    assert!(matches!(sound::decode(&api.parse("mute").unwrap()), Some(Op::SetMute(m)) if m.mode() == Mute::Toggle));
    assert!(api.parse("volume 101").is_err() && api.parse("volume loud").is_err() && api.parse("louder").is_err());
    let state = State { available: true, volume: 40, muted: true, output: "Built-in Audio Stereo".into(), ..State::default() };
    assert_eq!(api.reply(&state.encode_to_vec()), "volume 40%, muted, output Built-in Audio Stereo");
    assert_eq!(api.reply(&State { problem: "no PipeWire".into(), ..State::default() }.encode_to_vec()), "no sound output: no PipeWire");
    let up = api.parse("up").unwrap();
    assert!(api.pending(&up, &State { busy: true, ..state.clone() }.encode_to_vec()) && !api.pending(&up, &state.encode_to_vec()));
    let done = |error: &str| sound::event(Happened::Done(Done { error: error.into() }));
    assert_eq!(api.finished(&up, &done("")), Some(Ok("done".into())));
    assert_eq!(api.finished(&up, &done("no answer")), Some(Err("failed: no answer".into())));
    assert_eq!(api.finished(&up, &sound::event(Happened::State(state))), None);
}

#[test]
fn the_ir_text_form_round_trips_and_waits_for_jobs() {
    use crate::api::files::{Answer, Names};
    use crate::api::ir::{self, Done, Happened, Job, Op, State};
    let api = crate::api::text("ir").unwrap();
    for words in ["get", "list", "show TV"] {
        assert!(!api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    for words in ["learn", "learn 30", "save TV Power", "send TV Power", "stop", "delete TV"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    assert!(matches!(ir::decode(&api.parse(r#"send "Living room" "Vol up""#).unwrap()), Some(Op::Send(s)) if s.remote == "Living room" && s.button == "Vol up"));
    assert!(matches!(ir::decode(&api.parse("learn").unwrap()), Some(Op::Learn(l)) if l.secs == 0));
    assert!(api.parse("learn 51").is_err() && api.parse("learn 0").is_err() && api.parse("send TV").is_err());

    let state = |job: Job| State { job: job as i32, sending: "TV/Power".into(), learned: "NEC 04/08".into(), sendable: true, ..State::default() };
    assert_eq!(api.reply(&ir::reply(state(Job::None), None)), "idle, learned NEC 04/08");
    assert_eq!(api.reply(&ir::reply(state(Job::Sending), None)), "sending TV/Power…, learned NEC 04/08");
    let names = |n: &[&str]| Some(Answer::Names(Names { names: n.iter().map(|s| s.to_string()).collect() }));
    assert_eq!(api.reply(&ir::reply(State::default(), names(&["TV", "Fan"]))), "TV\nFan");
    assert_eq!(api.reply(&ir::reply(State::default(), names(&[]))), "no remotes");
    assert_eq!(api.reply(&ir::reply(State::default(), Some(Answer::Text("Filetype: IR signals file\n".into())))), "Filetype: IR signals file\n");
    assert_eq!(api.reply(&ir::reply(State { problem: "no IR device".into(), learned: "RAW 38k 67 edges".into(), ..State::default() }, None)), "idle, learned RAW 38k 67 edges (cannot be sent), no IR device");

    let learn = api.parse("learn 5").unwrap();
    assert!(api.pending(&learn, &ir::reply(state(Job::Learning), None)) && !api.pending(&learn, &ir::reply(state(Job::None), None)));
    assert!(!api.pending(&api.parse("list").unwrap(), &ir::reply(state(Job::Learning), None)));
    let done = |job: Job, error: &str, summary: &str| ir::event(Happened::Done(Done { job: job as i32, error: error.into(), summary: summary.into() }));
    assert_eq!(api.finished(&learn, &done(Job::Learning, "", "NEC 04/08")), Some(Ok("learned NEC 04/08".into())));
    assert_eq!(api.finished(&learn, &done(Job::Learning, "no signal", "")), Some(Err("no signal".into())));
    assert_eq!(api.finished(&learn, &done(Job::Sending, "", "")), None, "another job's Done");
    assert_eq!(api.finished(&api.parse("send TV Power").unwrap(), &done(Job::Sending, "", "")), Some(Ok("sent".into())));
    assert_eq!(api.finished(&learn, &ir::event(Happened::State(state(Job::None)))), None);
}

#[test]
fn a_ringer_wakes_the_wake_until_drained() {
    use std::os::fd::AsRawFd;
    let wake = crate::Wake::new().unwrap();
    let readable = |w: &crate::Wake| {
        let mut pfd = libc::pollfd { fd: w.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: polling our own eventfd without waiting.
        unsafe { libc::poll(&mut pfd, 1, 0) == 1 }
    };
    assert!(!readable(&wake));
    let ringer = wake.ringer().unwrap();
    std::thread::spawn(move || ringer.ring()).join().unwrap();
    assert!(readable(&wake));
    wake.drain();
    assert!(!readable(&wake));
}

#[test]
fn the_nfc_text_form_round_trips_and_waits_for_reads_only() {
    use crate::api::files::Answer;
    use crate::api::nfc::{self, Done, Emulation, Happened, Job, Op, State, Tag, Technology};
    let api = crate::api::text("nfc").unwrap();
    for words in ["get", "list", "show card"] {
        assert!(!api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    for words in ["read", "read 10", "read b", "read 10 v", "save", "save card", "emulate card", "emulate card 600", "stop", "delete card"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    assert!(matches!(nfc::decode(&api.parse("read 10 f").unwrap()), Some(Op::Read(r)) if r.secs == 10 && r.technology() == Technology::F));
    assert!(matches!(nfc::decode(&api.parse("read v").unwrap()), Some(Op::Read(r)) if r.secs == 0 && r.technology() == Technology::V));
    assert!(matches!(nfc::decode(&api.parse("read 5 auto").unwrap()), Some(Op::Read(r)) if r.secs == 5 && r.technology() == Technology::Auto));
    assert!(matches!(nfc::decode(&api.parse("save").unwrap()), Some(Op::Save(s)) if s.name.is_empty()));
    assert!(matches!(nfc::decode(&api.parse(r#"emulate "Office card""#).unwrap()), Some(Op::Emulate(e)) if e.name == "Office card" && e.secs == 0));
    assert!(api.parse("read 51").is_err() && api.parse("read 10 x").is_err() && api.parse("emulate card 601").is_err() && api.parse("save a b").is_err());

    let tag = Tag { kind: "NTAG215".into(), uid: "04 44 61 62 D3 2A 81".into(), atqa: 0x44, sak: 0, memory: 504, ndef: "https://example.com".into() };
    let state = |job: Job| State {
        job: job as i32,
        tag: Some(tag.clone()),
        emulation: (job == Job::Emulating).then(|| Emulation { name: "card".into(), field: true, selects: 3, reads: 5, writes: 0 }),
        ..State::default()
    };
    assert_eq!(api.reply(&nfc::reply(state(Job::None), None)), "idle\nlast tag: NTAG215 04 44 61 62 D3 2A 81 (ATQA 0044, SAK 00), 504 bytes, NDEF https://example.com");
    assert!(api.reply(&nfc::reply(state(Job::Emulating), None)).starts_with("emulating card: field on, 3 selects, 5 reads, 0 writes\n"));
    assert_eq!(api.reply(&nfc::reply(State::default(), Some(Answer::Saved("NTAG215_04446162".into())))), "saved as NTAG215_04446162");

    let read = api.parse("read 5").unwrap();
    assert!(api.pending(&read, &nfc::reply(state(Job::Reading), None)) && !api.pending(&read, &nfc::reply(state(Job::None), None)));
    assert!(!api.pending(&api.parse("emulate card").unwrap(), &nfc::reply(state(Job::Emulating), None)), "an emulation returns at once");
    let done = |job: Job, error: &str, summary: &str| nfc::event(Happened::Done(Done { job: job as i32, error: error.into(), summary: summary.into() }));
    assert_eq!(api.finished(&read, &done(Job::Reading, "", "NTAG215 04 44 61 62 D3 2A 81")), Some(Ok("read NTAG215 04 44 61 62 D3 2A 81".into())));
    assert_eq!(api.finished(&read, &done(Job::Reading, "no tag", "")), Some(Err("no tag".into())));
    assert_eq!(api.finished(&read, &done(Job::Emulating, "", "")), None);
    assert_eq!(api.event(&done(Job::Emulating, "", "card: 5 reads")), "card: 5 reads");
}

#[test]
fn the_subghz_text_form_round_trips_and_waits_for_jobs() {
    use crate::api::subghz::{self, Done, Happened, Heard, Job, Op, State};
    let api = crate::api::text("subghz").unwrap();
    for words in ["get", "list", "show garage"] {
        assert!(!api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    for words in ["scan", "scan 20", "scan 20 868350 fixed raw", "send garage", "send garage 5", "stop", "delete garage"] {
        assert!(api.needs_control(&api.parse(words).unwrap()), "{words}");
    }
    assert!(matches!(subghz::decode(&api.parse("scan raw 20 868350").unwrap()), Some(Op::Scan(s)) if s.secs == 20 && s.khz == 868_350 && s.keep_raw && !s.fixed));
    assert!(matches!(subghz::decode(&api.parse("scan").unwrap()), Some(Op::Scan(s)) if s == subghz::Scan::default()));
    assert!(api.parse("scan 51").is_err() && api.parse("scan 10 20 30").is_err() && api.parse("send garage 21").is_err());

    let heard = Heard { name: "scan1203-01-princeton".into(), proto: "Princeton".into(), key: "0x123456".into(), khz: 433_920, preset: "AM650".into(), dbm: Some(-61), known: false, count: 2, ..Heard::default() };
    let state = |job: Job| State { job: job as i32, khz: 433_920, preset: "AM650".into(), sweep: true, secs_left: 12, heard: vec![heard.clone()], region: "EU".into(), ..State::default() };
    assert_eq!(
        api.reply(&subghz::reply(state(Job::Scanning), None)),
        "scanning 433.92 MHz AM650 (sweep), 12 s left, 1 heard\n  Princeton 0x123456 433.92 MHz AM650 -61 dBm ×2, new: scan1203-01-princeton"
    );
    assert!(api.reply(&subghz::reply(state(Job::None), None)).starts_with("idle, region EU\n"));
    assert_eq!(api.event(&subghz::event(Happened::Heard(Heard { dbm: None, count: 1, known: true, ..heard.clone() }))), "heard Princeton 0x123456 433.92 MHz AM650, known: scan1203-01-princeton");

    let scan = api.parse("scan 20").unwrap();
    assert!(api.pending(&scan, &subghz::reply(state(Job::Scanning), None)) && !api.pending(&scan, &subghz::reply(state(Job::Sending), None)));
    let send = api.parse("send garage").unwrap();
    assert!(api.pending(&send, &subghz::reply(state(Job::Sending), None)));
    let done = |job: Job, error: &str, summary: &str| subghz::event(Happened::Done(Done { job: job as i32, error: error.into(), summary: summary.into() }));
    assert_eq!(api.finished(&scan, &done(Job::Scanning, "", "2 new, 1 known")), Some(Ok("2 new, 1 known".into())));
    assert_eq!(api.finished(&scan, &done(Job::Sending, "", "sent")), None);
    assert_eq!(api.finished(&send, &done(Job::Sending, "TX blocked in EU at 915.00 MHz", "")), Some(Err("TX blocked in EU at 915.00 MHz".into())));
    assert_eq!(api.finished(&send, &subghz::event(Happened::Heard(heard))), None);
}

#[test]
fn radio_files_rename_and_subghz_settings_have_text_forms() {
    use crate::api::files::Rename;
    use crate::api::subghz::{self, Op, Set, Settings, State};
    for engine in ["ir", "nfc", "subghz"] {
        let api = crate::api::text(engine).unwrap();
        let call = api.parse("rename Gate \"Front gate\"").unwrap();
        assert!(api.needs_control(&call), "{engine}");
        assert!(api.usage().contains("rename NAME TO") || api.usage().contains("rename REMOTE [BUTTON] TO"), "{engine}");
    }
    let api = crate::api::text("subghz").unwrap();
    assert!(matches!(subghz::decode(&api.parse("rename a b").unwrap()), Some(Op::Rename(Rename { name, to })) if name == "a" && to == "b"));
    assert_eq!(subghz::decode(&api.parse("set region us").unwrap()), Some(Op::Set(Set { region: Some("US".into()), ..Set::default() })));
    assert_eq!(subghz::decode(&api.parse("set power -10").unwrap()), Some(Op::Set(Set { tx_power: Some(-10), ..Set::default() })));
    assert_eq!(subghz::decode(&api.parse("set raw on").unwrap()), Some(Op::Set(Set { keep_raw: Some(true), ..Set::default() })));
    assert!(api.parse("set raw maybe").is_err() && api.parse("set volume 3").is_err() && api.parse("set khz x").is_err());
    let settings = Settings { region: "EU".into(), khz: 433_920, preset: "AM650".into(), tx_power: 10, keep_raw: false, ..Default::default() };
    let idle = State { region: "EU".into(), settings: Some(Box::new(settings)), ..State::default() };
    assert_eq!(api.reply(&subghz::reply(idle, None)), "idle, region EU\nsettings: 433.92 MHz AM650, +10 dBm, region EU, RAW not kept");
}

#[test]
fn put_takes_its_file_from_input() {
    use crate::api::files::Put;
    use crate::api::ir::{self, Op};
    let api = crate::api::text("ir").unwrap();
    let call = api.parse("put \"Living room\" replace").unwrap();
    let call = api.input(&call, "Filetype: IR signals file\n\"quoted\"\n".into()).unwrap();
    let put = Put { name: "Living room".into(), text: "Filetype: IR signals file\n\"quoted\"\n".into(), replace: true };
    assert_eq!(ir::decode(&call), Some(Op::Put(put)));
    assert!(api.needs_control(&call));
    assert!(api.input(&api.parse("list").unwrap(), String::new()).is_none());
    assert!(api.parse("put a b").is_err());
    for engine in ["nfc", "subghz"] {
        let api = crate::api::text(engine).unwrap();
        assert!(api.input(&api.parse("put x").unwrap(), "text".into()).is_some(), "{engine}");
    }
}

#[test]
fn ir_buttons_are_listed_renamed_deleted_and_held() {
    use crate::api::ir::{self, Button, DeleteButton, Op, Remote, RenameButton, Send, State};
    let api = crate::api::text("ir").unwrap();
    let op = |w: &str| ir::decode(&api.parse(w).unwrap());
    assert_eq!(op("rename TV Power \"Power off\""), Some(Op::RenameButton(RenameButton { remote: "TV".into(), button: "Power".into(), to: "Power off".into() })));
    assert_eq!(op("delete TV Power"), Some(Op::DeleteButton(DeleteButton { remote: "TV".into(), button: "Power".into() })));
    assert_eq!(op("send TV Power hold"), Some(Op::Send(Send { remote: "TV".into(), button: "Power".into(), hold: true })));
    assert!(!api.needs_control(&api.parse("buttons TV").unwrap()));
    assert!(api.needs_control(&api.parse("delete TV Power").unwrap()));
    let remote = Remote {
        name: "TV".into(),
        buttons: vec![
            Button { name: "Power".into(), signal: "NEC 04/08".into(), sendable: true },
            Button { name: "Odd".into(), signal: "RAW 455 kHz, 12 pulses".into(), sendable: false },
        ],
    };
    assert_eq!(api.reply(&ir::remote_reply(State::default(), remote)), "Power: NEC 04/08\nOdd: RAW 455 kHz, 12 pulses (cannot be sent)");
    assert_eq!(api.reply(&ir::remote_reply(State::default(), Remote { name: "TV".into(), buttons: vec![] })), "TV: no buttons");
}

#[test]
fn ir_library_text_calls_round_trip() {
    use crate::api::{TextApi, ir::*};
    let text = Text;
    let library = text.parse("library TV").unwrap();
    assert_eq!(decode(&library), Some(Op::Library(Library { kind: "TV".into() })));
    assert!(!text.needs_control(&library));
    let target = CodeAt { kind: "TV".into(), brand: "Samsung".into(), button: "Power".into(), index: 2 };
    for (words, op) in [
        ("sweep TV Samsung Power 2", Op::Sweep(target.clone())),
        ("send-code TV Samsung Power 2", Op::SendCode(target.clone())),
        ("save-code TV Samsung Power 2 den power", Op::SaveCode(SaveCode {
            code: Some(target.clone()), remote: "den".into(), button_name: "power".into(),
        })),
    ] {
        let call = text.parse(words).unwrap();
        assert_eq!(decode(&call), Some(op));
        assert!(text.needs_control(&call));
    }
    let code = event(Happened::Code(Code { at: Some(target), total: 4, proto: "NEC".into() }));
    assert_eq!(text.event(&code), "Power 3/4 NEC");
}

#[test]
fn nfc_text_calls_show_the_last_tag_and_parse_a_typed_uid() {
    use crate::api::{TextApi, nfc::*};
    let text = Text;
    let show = text.parse("show").unwrap();
    assert_eq!(decode(&show), Some(Op::Show(Show { name: String::new(), details_only: true })));
    assert!(!text.needs_control(&show));
    let emulate = text.parse(r#"emulate-uid "04 12 34 56 78 9A BC" 5"#).unwrap();
    assert_eq!(decode(&emulate), Some(Op::Emulate(Emulate { uid: vec![4, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC], secs: 5, ..Emulate::default() })));
    assert!(text.needs_control(&emulate));
    assert!(text.parse("emulate-uid 012345").is_err());
    assert!(text.parse("emulate-uid ffffffgf").is_err());
}

#[test]
fn nfc_sector_read_and_verified_write_have_distinct_jobs_and_private_wifi_input() {
    use crate::api::{TextApi, nfc::*};
    let sectors = Text.parse("read-sectors 10 112233445566").unwrap();
    assert_eq!(decode(&sectors), Some(Op::ReadSectors(ReadSectors { key: Some(0x112233445566), secs: 10 })));
    let request = Text.parse("write wifi fixture 12").unwrap();
    let request = Text.input(&request, "secret123\r\n".into()).unwrap();
    assert_eq!(decode(&request), Some(Op::Write(Write {
        secs: 12, content: Some(WriteContent::Wifi(WifiRecord { ssid: "fixture".into(), password: "secret123".into() })),
    })));
    let started = reply(State { job: Job::Writing as i32, ..State::default() }, None);
    assert!(Text.pending(&request, &started));
    assert!(!Text.reply(&started).contains("secret"));
    let done = event(Happened::Done(Done { job: Job::Writing as i32, error: String::new(), summary: "written and verified".into() }));
    assert_eq!(Text.finished(&request, &done), Some(Ok("written and verified".into())));
    assert_eq!(Text.finished(&sectors, &done), None);
}

#[test]
fn watched_link_orders_events_around_snapshots() {
    use crate::{EngineLink, LinkNews};
    use megalink_proto::{Body, Done, EngineEvent, EngineReply, Envelope, Reader};
    use std::io::Write;

    let dir = std::env::temp_dir().join(format!("pupin-engine-link-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let mut reader = Reader::new();
        for id in 1..=3 {
            let request = loop {
                if let Some(request) = reader.next_message().unwrap() {
                    break request;
                }
                let mut buf = [0; 256];
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                reader.push(&buf[..n]);
            };
            assert_eq!(request.id, id);
            let frames = if id == 1 {
                vec![Envelope::new(id, Body::Done(Done {}))]
            } else {
                let data = if id == 2 { 1 } else { 4 };
                let event = |value| Envelope::new(0, Body::EngineEvent(EngineEvent { engine: "test".into(), data: vec![value] }));
                vec![
                    event(data),
                    Envelope::new(id, Body::EngineReply(EngineReply { data: vec![data + 1] })),
                    event(data + 2),
                ]
            };
            let wire: Vec<u8> = frames.into_iter().flat_map(|frame| frame.to_wire().unwrap()).collect();
            stream.write_all(&wire).unwrap();
        }
        assert_eq!(stream.read(&mut [0]).unwrap(), 0);
    });

    let now = Instant::now();
    let (mut link, news) = EngineLink::open("test", path, get(), now);
    assert_eq!(news, [LinkNews::Connected(vec![2]), LinkNews::Event(vec![3])]);
    assert_eq!(
        link.call(set(5), true, now),
        [LinkNews::BeforeReply(vec![4]), LinkNews::Reply(vec![5]), LinkNews::Event(vec![6])],
    );
    drop(link);
    server.join().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

struct DeviceOnly;

impl Engine for DeviceOnly {
    fn name(&self) -> &'static str { "test" }
    fn needs_control(&self, _: &[u8]) -> bool { true }
    fn requires_device_user(&self, _: &[u8]) -> bool { true }
    fn handle(&mut self, _: &[u8], _: Instant) -> Result<Outcome, Refusal> {
        Ok(Outcome::reply(vec![]))
    }
}

#[test]
fn a_device_only_call_is_refused_to_other_clients() {
    let (path, host) = start("device-only", Setup::default(), Box::new(DeviceOnly));
    let mut client = Client::at(&path).unwrap();
    assert_eq!(refused(client.call("test", vec![], true, WAIT)), FailureCode::Unsupported);
    drop(client);
    host.join().unwrap();

    let me = unsafe { libc::getuid() };
    let (path, host) = start("device-only-local", Setup { device_uid: me, ..Setup::default() }, Box::new(DeviceOnly));
    let mut client = Client::at(&path).unwrap();
    assert!(client.call("test", vec![], true, WAIT).is_ok());
    drop(client);
    host.join().unwrap();
}

#[test]
fn subghz_stop_targets_the_observed_job(){
 use crate::api::subghz::{self as api,Op,Job,State};
 let text=crate::api::text("subghz").unwrap();
 let reply=api::reply(State{job:Job::Scanning as i32,job_id:97,..Default::default()},None);
 assert_eq!(api::stop_current(&reply).unwrap().unwrap(),text.parse("stop 97").unwrap());
 assert!(api::stop_current(&api::reply(State::default(),None)).unwrap().is_none());
 assert!(api::stop_current(&[]).is_err());
 assert!(text.parse("stop 0").is_err());
 assert!(matches!(api::decode(&text.parse("set protocol nice-flo").unwrap()),Some(Op::Set(set)) if set.protocol.as_deref()==Some("Nice FLO")));
 assert!(text.parse("set rssi -7").is_err());
}

#[test]
fn subghz_clients_can_alternate_without_stealing_control_or_skipping_permissions() {
    struct Radio(TestEngine);
    impl Engine for Radio {
        fn name(&self)-> &'static str {crate::api::subghz::NAME}
        fn needs_control(&self,data:&[u8])->bool {self.0.needs_control(data)}
        fn handle(&mut self,data:&[u8],now:Instant)->Result<Outcome,Refusal>{self.0.handle(data,now)}
    }
    let (path,host)=start("shared-radio",Setup::default(),Box::new(Radio(TestEngine::default())));
    let mut a=Client::at(&path).unwrap();
    let mut b=Client::at(&path).unwrap();
    let engine=crate::api::subghz::NAME;
    assert_eq!(value(&a.call(engine,set(1),true,WAIT).unwrap()),1);
    assert_eq!(refused(b.call(engine,set(2),false,WAIT)),FailureCode::BadRequest);
    assert_eq!(value(&b.call(engine,set(2),true,WAIT).unwrap()),2);
    assert_eq!(value(&a.call(engine,set(3),true,WAIT).unwrap()),3);
    drop((a,b));
    host.join().unwrap();
}

use megalink_proto::*;

fn fixture(name: &str) -> Vec<u8> {
    let hex = include_str!("fixtures/v1.hex")
        .lines()
        .find_map(|line| line.strip_prefix(name).and_then(|s| s.strip_prefix(' ')))
        .expect("fixture exists");
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn read(name: &str) -> Envelope {
    let bytes = fixture(name);
    let mut reader = Reader::new();
    for byte in &bytes[..bytes.len() - 1] {
        reader.push(&[*byte]);
        assert!(reader.next_message().unwrap().is_none());
    }
    reader.push(&bytes[bytes.len() - 1..]);
    let message = reader.next_message().unwrap().unwrap();
    assert!(reader.next_message().unwrap().is_none());
    message
}

#[test]
fn v1_messages_keep_wire_compatibility() {
    let cases = [
        (
            "hello",
            Envelope::new(
                7,
                Body::Hello(Hello {
                    version: VERSION,
                    caps: CAP_MIRROR | CAP_KEYS,
                    client: "test".into(),
                }),
            ),
        ),
        (
            "welcome",
            Envelope::new(
                7,
                Body::Welcome(Welcome {
                    version: VERSION,
                    caps: CAP_MIRROR | CAP_KEYS | CAP_TEXT | CAP_APPS | CAP_ENGINES,
                    width: WIDTH as u32,
                    height: HEIGHT as u32,
                    device: "zero".into(),
                    access: SessionAccess::View as i32,
                }),
            ),
        ),
        (
            "legacy_welcome",
            Envelope::new(
                7,
                Body::Welcome(Welcome {
                    version: VERSION,
                    caps: CAP_MIRROR | CAP_KEYS | CAP_TEXT | CAP_APPS | CAP_ENGINES,
                    width: WIDTH as u32,
                    height: HEIGHT as u32,
                    device: "zero".into(),
                    access: SessionAccess::Unreported as i32,
                }),
            ),
        ),
        (
            "key",
            Envelope::new(
                8,
                Body::Key(Key {
                    name: "enter".into(),
                    action: KeyAction::Down as i32,
                }),
            ),
        ),
        (
            "engine_call",
            Envelope::new(
                9,
                Body::EngineCall(EngineCall {
                    engine: "test".into(),
                    data: vec![1, 2, 3],
                    control: true,
                }),
            ),
        ),
        (
            "engine_event",
            Envelope::new(
                0,
                Body::EngineEvent(EngineEvent {
                    engine: "test".into(),
                    data: vec![5, 6],
                }),
            ),
        ),
        (
            "failure",
            Envelope::new(
                9,
                Body::Failure(Failure {
                    code: FailureCode::Denied as i32,
                    message: "denied".into(),
                }),
            ),
        ),
        ("done", Envelope::new(8, Body::Done(Done {}))),
        (
            "state",
            Envelope::new(
                10,
                Body::State(State {
                    foreground: "home".into(),
                    screen_on: true,
                    locked: false,
                    mirror: false,
                }),
            ),
        ),
    ];
    let remaining = [
        (
            "state_locked",
            Envelope::new(
                10,
                Body::State(State {
                    foreground: "home".into(),
                    screen_on: true,
                    locked: true,
                    mirror: false,
                }),
            ),
        ),
        (
            "state_mirror",
            Envelope::new(
                10,
                Body::State(State {
                    foreground: "home".into(),
                    screen_on: true,
                    locked: false,
                    mirror: true,
                }),
            ),
        ),
        (
            "frame_pull",
            Envelope::new(13, Body::FramePull(FramePull { full: true })),
        ),
        ("text_pull", Envelope::new(14, Body::TextPull(TextPull {}))),
        (
            "text",
            Envelope::new(
                14,
                Body::Text(Text {
                    available: true,
                    seq: 6,
                    text: "Home".into(),
                }),
            ),
        ),
        (
            "settle",
            Envelope::new(
                15,
                Body::Settle(Settle {
                    quiet_ms: 50,
                    timeout_ms: 1000,
                }),
            ),
        ),
        (
            "until",
            Envelope::new(
                16,
                Body::Until(Until {
                    text: "Home".into(),
                    timeout_ms: 1000,
                }),
            ),
        ),
        ("apps_pull", Envelope::new(17, Body::AppsPull(AppsPull {}))),
        (
            "apps",
            Envelope::new(
                17,
                Body::Apps(Apps {
                    apps: vec![App {
                        id: "hello".into(),
                        name: "Hello".into(),
                        running: true,
                    }],
                }),
            ),
        ),
        (
            "app_start",
            Envelope::new(18, Body::AppStart(AppStart { id: "hello".into() })),
        ),
        ("app_stop", Envelope::new(19, Body::AppStop(AppStop {}))),
        (
            "state_pull",
            Envelope::new(10, Body::StatePull(StatePull {})),
        ),
        (
            "mirror",
            Envelope::new(20, Body::Mirror(Mirror { on: true })),
        ),
        ("wake", Envelope::new(21, Body::Wake(Wake {}))),
        (
            "engine_reply",
            Envelope::new(9, Body::EngineReply(EngineReply { data: vec![4] })),
        ),
        (
            "engine_watch",
            Envelope::new(
                22,
                Body::EngineWatch(EngineWatch {
                    engine: "test".into(),
                }),
            ),
        ),
        (
            "engines_pull",
            Envelope::new(23, Body::EnginesPull(EnginesPull {})),
        ),
        (
            "engines",
            Envelope::new(
                23,
                Body::Engines(Engines {
                    names: vec!["power".into(), "wifi".into()],
                }),
            ),
        ),
    ];
    for (name, expected) in cases.into_iter().chain(remaining) {
        assert_eq!(read(name), expected, "{name}");
        assert_eq!(expected.to_wire().unwrap(), fixture(name), "{name}");
    }
    assert_eq!(read("unknown_field"), read("hello"));
    assert_eq!(read("unknown_body"), Envelope { id: 5, body: None });
}

#[test]
fn v1_frame_decoder_recovers_after_missing_delta() {
    let Some(Body::Frame(key)) = read("black_frame").body else {
        panic!("missing frame")
    };
    let Some(Body::Frame(delta)) = read("row_delta").body else {
        panic!("missing delta")
    };
    let mut decoder = Decoder::new();
    assert!(decoder.apply(&delta).is_err());
    decoder.apply(&key).unwrap();
    assert_eq!(decoder.frame(), vec![0; FRAME_BYTES]);
    decoder.apply(&delta).unwrap();
    let mut expected = vec![0; FRAME_BYTES];
    expected[5 * ROW_BYTES..6 * ROW_BYTES].fill(0x5a);
    assert_eq!(decoder.frame(), expected);
    assert!(decoder.apply(&delta).is_err());
    assert_eq!(decoder.frame(), expected);
    decoder.apply(&key).unwrap();
    assert_eq!(decoder.frame(), vec![0; FRAME_BYTES]);
}

#[test]
fn v1_constants_and_discriminants_are_stable() {
    assert_eq!(VERSION, 1);
    assert_eq!(MAX_MESSAGE, 1_048_576);
    assert_eq!(
        [CAP_MIRROR, CAP_KEYS, CAP_TEXT, CAP_APPS, CAP_ENGINES],
        [1, 2, 4, 8, 16]
    );
    assert_eq!(
        [
            SessionAccess::Unreported,
            SessionAccess::Local,
            SessionAccess::View,
            SessionAccess::Control
        ]
        .map(|v| v as i32),
        [0, 1, 2, 3]
    );
    assert_eq!(
        [KeyAction::Tap, KeyAction::Down, KeyAction::Up].map(|v| v as i32),
        [0, 1, 2]
    );
    assert_eq!(
        [
            FailureCode::Unknown,
            FailureCode::Unsupported,
            FailureCode::BadRequest,
            FailureCode::Timeout,
            FailureCode::Busy,
            FailureCode::NotFound,
            FailureCode::Denied
        ]
        .map(|v| v as i32),
        [0, 1, 2, 3, 4, 5, 6]
    );
    assert_eq!(
        (WIDTH, HEIGHT, ROW_BYTES, FRAME_BYTES),
        (320, 170, 640, 108_800)
    );
}

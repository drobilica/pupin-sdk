use super::*;
use crate::{Keyboard, Screen, Server};
use megalink_proto::{
    Body, EngineCall, Envelope, FramePull, Hello, Key, KeyAction, Reader, SessionAccess, VERSION,
};
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::SocketAddr;
use std::path::Path;

struct TestScreen;

impl Screen for TestScreen {
    fn read(&mut self, frame: &mut [u8]) -> io::Result<()> {
        frame.fill(0);
        Ok(())
    }
}

struct TestKeys(mpsc::Sender<(u16, bool)>);

impl Keyboard for TestKeys {
    fn set(&mut self, code: u16, down: bool) -> io::Result<()> {
        self.0.send((code, down)).map_err(io::Error::other)
    }
}

fn command(dir: &Path, line: &str) -> String {
    let mut local = UnixStream::connect(dir.join("admin")).unwrap();
    local
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    writeln!(local, "{line}").unwrap();
    let mut response = String::new();
    local.read_to_string(&mut response).unwrap();
    response
}

fn roundtrip(stream: &mut SecureStream, id: u32, body: Body) -> Body {
    stream
        .write_all(&Envelope::new(id, body).to_wire().unwrap())
        .unwrap();
    stream.flush().unwrap();
    let mut rx = Reader::new();
    let mut buf = [0; 4096];
    loop {
        let count = stream.read(&mut buf).unwrap();
        assert!(count > 0);
        rx.push(&buf[..count]);
        while let Some(message) = rx.next_message().unwrap() {
            if message.id == id {
                return message.body.unwrap();
            }
        }
    }
}

#[test]
fn paired_roles_and_revoke_share_the_real_request_router() {
    let dir = std::env::temp_dir().join(format!("megalink-wifi-tests-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let network = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = network.local_addr().unwrap();
    let local = UnixListener::bind(dir.join("admin")).unwrap();
    let stop = Wake::new().unwrap();
    let stop_server = stop.ringer().unwrap();
    let (keys, key_rx) = mpsc::channel();
    let (ready, started) = mpsc::sync_channel(0);
    let server_dir = dir.clone();
    let server = std::thread::spawn(move || {
        let server = Wireless::start(
            network,
            local,
            server_dir.join("keys"),
            unsafe { libc::getuid() },
            || true,
        )
        .unwrap();
        let shell = SocketAddr::from_pathname(server_dir.join("shell")).unwrap();
        let mut router = Server::new(
            TestScreen,
            TestKeys(keys),
            shell,
            &server_dir,
            "Test device".into(),
        );
        router.listen(server);
        ready.send(()).unwrap();
        router.run(Some(stop.as_raw_fd())).unwrap();
    });
    started.recv().unwrap();
    let enrol = |permission: &str| {
        let reply = command(&dir, &format!("pair {permission}"));
        let code = reply.split_whitespace().nth(2).expect("pairing reply");
        let peer = Identity::generate().unwrap();
        let mut pin = None;
        megalink_secure::pair_client(
            TcpStream::connect(address).unwrap(),
            &peer,
            code,
            "Test PC",
            |key| {
                pin = Some(key);
                Ok(())
            },
        )
        .unwrap();
        let pin = pin.unwrap();
        let mut stream =
            megalink_secure::connect_client(TcpStream::connect(address).unwrap(), &peer, &pin)
                .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let hello = roundtrip(
            &mut stream,
            1,
            Body::Hello(Hello {
                version: VERSION,
                ..Hello::default()
            }),
        );
        let Body::Welcome(welcome) = hello else {
            panic!("expected Welcome")
        };
        let control = permission == "control";
        assert_eq!(
            welcome.access(),
            if control {
                SessionAccess::Control
            } else {
                SessionAccess::View
            }
        );
        assert_eq!(
            roundtrip(
                &mut stream,
                90,
                Body::Hello(Hello {
                    version: VERSION,
                    ..Hello::default()
                })
            ),
            Body::Welcome(welcome),
        );
        (peer, pin, stream)
    };
    let (_view_peer, _, mut view) = enrol("view");
    assert!(matches!(
        roundtrip(&mut view, 2, Body::FramePull(FramePull { full: true })),
        Body::Frame(_)
    ));
    let denied = roundtrip(
        &mut view,
        3,
        Body::EngineCall(EngineCall {
            engine: "power".into(),
            control: false,
            data: Vec::new(),
        }),
    );
    assert!(matches!(denied, Body::Failure(_)));
    let key = Body::Key(Key {
        name: "right".into(),
        action: KeyAction::Down as i32,
    });
    assert!(matches!(
        roundtrip(&mut view, 4, key.clone()),
        Body::Failure(_)
    ));
    assert!(key_rx.try_recv().is_err());
    let (control_peer, pin, mut control) = enrol("control");
    assert!(matches!(roundtrip(&mut control, 2, key), Body::Done(_)));
    let (code, down) = key_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(down);
    let key = key_text(&control_peer.public_key());
    assert_eq!(command(&dir, &format!("revoke {key}")), "ok\n");
    assert_eq!(
        key_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
        (code, false)
    );
    assert!(
        megalink_secure::connect_client(TcpStream::connect(address).unwrap(), &control_peer, &pin)
            .is_err()
    );
    stop_server.ring();
    server.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

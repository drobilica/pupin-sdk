use super::*;
use megalink_proto::{Encoder, FRAME_BYTES, Reader, Welcome};
use megalink_secure::{Greeting, Handshake, Identity};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener};
use std::path::PathBuf;
use std::thread;

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn snapshot_decodes_deltas_clears_on_sleep_and_detects_a_dropped_pull() {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "megalink-web-{}-{:x}",
        std::process::id(),
        u64::from_ne_bytes(random),
    )));
    let store = Store::open(fixture.0.join("client")).unwrap();
    let identity = Identity::generate().unwrap();
    let client_key = store.identity().unwrap().public_key();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    store.save_pin(&address, &identity.public_key()).unwrap();

    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let (handshake, greeting) = Handshake::accept(socket).unwrap();
        assert!(matches!(greeting, Greeting::Connect));
        let (mut stream, _, _) = handshake
            .connect(&identity, |key| {
                (*key == client_key).then_some(megalink_secure::Role::View)
            })
            .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = Reader::new();
        let mut encoder = Encoder::new();
        let mut frame = vec![0; FRAME_BYTES];
        let mut states = 0;
        let mut pulls = 0;
        loop {
            let request = loop {
                if let Some(request) = reader.next_message().unwrap() {
                    break request;
                }
                let mut bytes = [0; 4096];
                let n = stream.read(&mut bytes).unwrap();
                assert!(n > 0);
                reader.push(&bytes[..n]);
            };
            let reply = match request.body.unwrap() {
                Body::Hello(_) => Body::Welcome(Welcome {
                    access: SessionAccess::View as i32,
                    ..Welcome::default()
                }),
                Body::StatePull(_) => {
                    states += 1;
                    Body::State(State {
                        screen_on: states != 6,
                        ..State::default()
                    })
                }
                Body::FramePull(pull) => {
                    pulls += 1;
                    if pulls == 5 {
                        stream.socket().shutdown(Shutdown::Both).unwrap();
                        return;
                    }
                    if pulls == 3 {
                        assert!(!pull.full);
                        continue;
                    }
                    assert_eq!(pull.full, pulls != 2);
                    if pull.full {
                        encoder.reset();
                    }
                    frame[pulls] = pulls as u8;
                    Body::Frame(encoder.update(&frame).unwrap())
                }
                other => panic!("unexpected viewer request {other:?}"),
            };
            stream
                .write_all(&Envelope::new(request.id, reply).to_wire().unwrap())
                .unwrap();
            stream.flush().unwrap();
        }
    });

    let mut viewer = View::open(&store, &address).unwrap();
    assert_eq!(viewer.frame().unwrap().unwrap()[1], 1);
    let delta = viewer.frame().unwrap().unwrap();
    assert_eq!(&delta[1..3], &[1, 2]);
    assert!(viewer.frame().unwrap().is_none());
    assert_eq!(viewer.frame().unwrap().unwrap()[4], 4);
    assert!(viewer.frame().is_err());
    server.join().unwrap();
}

use super::*;
use crate::Transport;
use megalink_proto::*;
use megalink_secure::{Handshake, Identity, Role, SecureStream, connect_client};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

const LIMIT: Duration = Duration::from_secs(5);

fn receive(stream: &mut SecureStream) -> Envelope {
    let mut reader = Reader::new();
    let mut byte = [0];
    loop {
        stream.read_exact(&mut byte).unwrap();
        reader.push(&byte);
        if let Some(message) = reader.next_message().unwrap() {
            return message;
        }
    }
}

fn reply(stream: &mut SecureStream, id: u32, body: Body) {
    stream
        .write_all(&Envelope::new(id, body).to_wire().unwrap())
        .unwrap();
}

fn fixture(
    sessions: usize,
    serve: impl Fn(usize, &mut SecureStream) + Send + 'static,
) -> (Link, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let device = Identity::generate().unwrap();
    let client = Identity::generate().unwrap();
    let peer = client.public_key();
    let pin = device.public_key();
    let server = thread::spawn(move || {
        for i in 0..sessions {
            let start = Instant::now();
            let socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && start.elapsed() < LIMIT =>
                    {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(e) => panic!("accept session {i}: {e}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            let (channel, _) = Handshake::accept(socket).unwrap();
            let (mut stream, _, _) = channel
                .connect(&device, |key| (*key == peer).then_some(Role::Control))
                .unwrap();
            stream.set_read_timeout(Some(LIMIT)).unwrap();
            let hello = receive(&mut stream);
            assert!(matches!(hello.body, Some(Body::Hello(_))));
            reply(
                &mut stream,
                hello.id,
                Body::Welcome(Welcome {
                    version: VERSION,
                    access: SessionAccess::Control as i32,
                    ..Default::default()
                }),
            );
            serve(i, &mut stream);
        }
    });
    let link = WirelessTarget::new(Some(address), None)
        .unwrap()
        .connect_with(move |ble, addr| {
            assert!(!ble);
            let secure = connect_client(TcpStream::connect(addr).unwrap(), &client, &pin).unwrap();
            Link::hello(Transport::Wifi(Box::new(secure)), None, "test")
        })
        .unwrap();
    (link, server)
}

fn state(stream: &mut SecureStream) {
    let request = receive(stream);
    assert!(matches!(request.body, Some(Body::StatePull(_))));
    reply(
        stream,
        request.id,
        Body::State(State {
            foreground: "home".into(),
            ..Default::default()
        }),
    );
}

#[test]
fn truncated_frame_recovers_state_then_requests_fresh_pixels() {
    let (mut link, server) = fixture(2, |i, stream| {
        if i == 1 {
            state(stream);
        }
        let request = receive(stream);
        assert!(matches!(
            request.body,
            Some(Body::FramePull(FramePull { full: true }))
        ));
        let pixels = vec![i as u8; FRAME_BYTES];
        let frame = Body::Frame(Encoder::new().update(&pixels).unwrap());
        let bytes = Envelope::new(request.id, frame).to_wire().unwrap();
        if i == 0 {
            stream.write_all(&bytes[..bytes.len() / 2]).unwrap();
        } else {
            thread::sleep(Duration::from_millis(75));
            stream.write_all(&bytes).unwrap();
        }
    });
    let Body::Frame(frame) = link
        .ask(Body::FramePull(FramePull { full: true }), LIMIT)
        .unwrap()
    else {
        panic!()
    };
    let mut decoder = Decoder::new();
    decoder.apply(&frame).unwrap();
    assert_eq!(decoder.frame(), vec![1; FRAME_BYTES]);
    server.join().unwrap();
}

#[test]
fn dropped_state_reply_recovers_once_and_lost_key_ack_is_never_replayed() {
    let (mut link, server) = fixture(2, |i, stream| {
        if i == 0 {
            assert!(matches!(receive(stream).body, Some(Body::StatePull(_))));
            thread::sleep(Duration::from_millis(250));
        } else {
            state(stream);
            assert!(matches!(receive(stream).body, Some(Body::Key(_))));
        }
    });
    let response = link
        .ask(Body::StatePull(StatePull {}), Duration::from_millis(120))
        .unwrap();
    assert!(matches!(response, Body::State(s) if s.foreground == "home"));
    let error = link.key("enter", KeyAction::Tap).unwrap_err();
    assert!(error.contains("not replayed"), "{error}");
    server.join().unwrap();
}

#[test]
fn fallback_only_for_unreachable_peers_and_retries_are_bounded() {
    let target = WirelessTarget::new(Some("primary".into()), Some("bond".into())).unwrap();
    let mut attempts = Vec::new();
    let result: Result<(), _> = retry(|| {
        target.select(false, |ble, addr| {
            attempts.push((ble, addr.to_owned()));
            Err(WirelessOpenError::Unreachable("offline".into()))
        })
    });
    assert!(result.is_err());
    assert_eq!(
        attempts,
        (0..3)
            .flat_map(|_| [(false, "primary".to_string()), (true, "bond".to_string())])
            .collect::<Vec<_>>()
    );
    let result: Result<(), _> = retry(|| {
        target.select(false, |ble, _| {
            assert!(!ble);
            Err(WirelessOpenError::Other("denied".into()))
        })
    });
    assert_eq!(result.unwrap_err(), "denied");
    let old = Welcome::default();
    let new = Welcome {
        access: SessionAccess::View as i32,
        ..old.clone()
    };
    assert!(check_session(&old, &new).is_err());
}

#[test]
fn stalled_wifi_feed_prioritizes_the_bond_even_when_wifi_can_handshake() {
    let target = WirelessTarget::new(Some("primary".into()), Some("bond".into())).unwrap();
    let healthy = |ble: bool, _: &str| Ok(ble);
    assert!(!target.select(false, healthy).unwrap());
    assert!(target.select(true, healthy).unwrap());
    let recovered = target.select(true, |ble, _| {
        if ble {
            Err(WirelessOpenError::Unreachable("offline".into()))
        } else {
            Ok("primary")
        }
    });
    assert_eq!(recovered.unwrap(), "primary");
}

#[test]
fn wifi_return_requires_two_answers_from_the_same_grant() {
    for complete in [false, true] {
        let (link, server) = fixture(1, move |_, stream| {
            state(stream);
            if complete {
                state(stream);
            }
        });
        let previous = link.welcome().clone();
        assert_eq!(
            crate::automatic::verify_return(link, &previous, true).is_ok(),
            complete
        );
        server.join().unwrap();
    }
}

#[test]
fn radio_wake_waits_for_a_read_and_only_changes_an_idle_off_radio() {
    use prost::Message;
    use pupin_engine::api::wifi;
    for (radio, job, wake) in [
        (true, wifi::Job::None, false),
        (false, wifi::Job::TurningOff, false),
        (false, wifi::Job::None, true),
    ] {
        let (mut link, server) = fixture(1, move |_, stream| {
            for i in 0..if wake { 3 } else { 2 } {
                let request = receive(stream);
                let Some(Body::EngineCall(call)) = request.body else {
                    panic!()
                };
                assert_eq!(call.engine, wifi::NAME);
                let op = wifi::decode(&call.data).unwrap();
                assert_eq!(call.control, i == 2);
                if i == 2 {
                    assert!(matches!(
                        op,
                        wifi::Op::SetRadio(wifi::SetRadio { on: true })
                    ));
                } else {
                    assert!(matches!(op, wifi::Op::Get(_)));
                }
                let state = wifi::State {
                    present: true,
                    radio,
                    job: if i == 0 { wifi::Job::Reading } else { job } as i32,
                    ..Default::default()
                };
                reply(
                    stream,
                    request.id,
                    Body::EngineReply(EngineReply {
                        data: state.encode_to_vec(),
                    }),
                );
            }
        });
        link.wake_radio().unwrap();
        server.join().unwrap();
    }
}

#[test]
fn viewer_rejects_wifi_that_only_delivers_small_replies() {
    let (link, server) = fixture(1, |_, stream| {
        state(stream);
        let second = receive(stream);
        assert!(matches!(second.body, Some(Body::StatePull(_))));
        reply(
            stream,
            second.id,
            Body::State(State {
                screen_on: true,
                ..Default::default()
            }),
        );
        let frame = receive(stream);
        assert!(matches!(
            frame.body,
            Some(Body::FramePull(FramePull { full: true }))
        ));
    });
    let previous = link.welcome().clone();
    assert!(matches!(
        crate::automatic::verify_return(link, &previous, true),
        Err(WirelessOpenError::Unreachable(_))
    ));
    server.join().unwrap();
}

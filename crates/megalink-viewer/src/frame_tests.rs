use super::*;
use megalink_proto::{Encoder, Envelope, FRAME_BYTES, Reader, State, VERSION, Welcome};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn receive(stream: &mut TcpStream) -> Envelope {
    let mut reader = Reader::new();
    let mut byte = [0; 1];
    loop {
        stream.read_exact(&mut byte).unwrap();
        reader.push(&byte);
        if let Some(message) = reader.next_message().unwrap() {
            return message;
        }
    }
}

fn reply(stream: &mut TcpStream, id: u32, body: Body) {
    stream
        .write_all(&Envelope::new(id, body).to_wire().unwrap())
        .unwrap();
}

#[test]
fn live_frames_survive_a_missing_display_state_reply() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = stop.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let hello = receive(&mut stream);
        assert!(matches!(hello.body, Some(Body::Hello(_))));
        reply(
            &mut stream,
            hello.id,
            Body::Welcome(Welcome {
                version: VERSION,
                access: SessionAccess::View as i32,
                ..Welcome::default()
            }),
        );
        let mut answered_state = false;
        let mut encoder = Encoder::new();
        let mut frame = vec![0u8; FRAME_BYTES];
        let deadline = Instant::now() + Duration::from_millis(6400);
        while Instant::now() < deadline {
            let message = receive(&mut stream);
            match message.body {
                Some(Body::StatePull(_)) if !answered_state => {
                    answered_state = true;
                    reply(
                        &mut stream,
                        message.id,
                        Body::State(State {
                            screen_on: true,
                            ..State::default()
                        }),
                    );
                }
                Some(Body::StatePull(_)) => {}
                Some(Body::FramePull(pull)) => {
                    if pull.full {
                        encoder.reset();
                    }
                    frame[0] = frame[0].wrapping_add(1);
                    reply(
                        &mut stream,
                        message.id,
                        Body::Frame(encoder.update(&frame).unwrap()),
                    );
                    std::thread::sleep(Duration::from_millis(45));
                }
                _ => panic!("unexpected viewer request"),
            }
        }
        server_stop.store(true, Ordering::Relaxed);
        let _ = stream.read_to_end(&mut Vec::new());
    });
    let mut link = Link::open(None, Some(address), "test-viewer").unwrap();
    let (_keys, commands) = mpsc::sync_channel(1);
    let latest = Mutex::new(Latest::default());
    let result = read_frames(&mut link, &commands, &latest, &stop, true, None);
    assert!(result.is_ok(), "{}", result.unwrap_err().message());
    server.join().unwrap();
    assert!(latest.into_inner().unwrap().revision > 1);
}

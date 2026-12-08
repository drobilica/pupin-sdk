use megalink_client::Link;
use megalink_proto::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(2);

fn accept(listener: &TcpListener) -> TcpStream {
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    stream.set_write_timeout(Some(DEADLINE)).unwrap();
    stream
}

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

fn welcome(stream: &mut TcpStream) {
    let hello = receive(stream);
    assert!(matches!(hello.body, Some(Body::Hello(_))));
    let response = Envelope::new(
        hello.id,
        Body::Welcome(Welcome {
            version: VERSION,
            caps: CAP_KEYS,
            width: WIDTH as u32,
            height: HEIGHT as u32,
            device: "fixture".into(),
            access: SessionAccess::Local as i32,
        }),
    );
    stream.write_all(&response.to_wire().unwrap()).unwrap();
}

#[test]
fn interrupted_command_is_not_replayed_and_fresh_session_reads_state() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        {
            let mut stream = accept(&listener);
            welcome(&mut stream);
            let command = receive(&mut stream);
            assert!(matches!(command.body, Some(Body::Key(_))));
            let reply = Envelope::new(command.id, Body::Done(Done {}))
                .to_wire()
                .unwrap();
            stream.write_all(&reply[..reply.len() - 1]).unwrap();
        }
        let mut stream = accept(&listener);
        welcome(&mut stream);
        let state = receive(&mut stream);
        assert!(matches!(state.body, Some(Body::StatePull(_))));
        let reply = Envelope::new(
            state.id,
            Body::State(State {
                foreground: "home".into(),
                screen_on: true,
                ..State::default()
            }),
        );
        stream.write_all(&reply.to_wire().unwrap()).unwrap();
    });

    let mut first = Link::open(None, Some(address.clone()), "test").unwrap();
    let error = first.key("enter", KeyAction::Tap).unwrap_err();
    assert!(error.contains("closed"), "{error}");
    drop(first);
    let mut second = Link::open(None, Some(address), "test").unwrap();
    let state = second.ask(Body::StatePull(StatePull {}), DEADLINE).unwrap();
    assert!(matches!(
        state,
        Body::State(State {
            screen_on: true,
            ..
        })
    ));
    server.join().unwrap();
}

#[test]
fn unanswered_request_has_a_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        welcome(&mut stream);
        assert!(matches!(
            receive(&mut stream).body,
            Some(Body::StatePull(_))
        ));
        let mut byte = [0; 1];
        assert_eq!(stream.read(&mut byte).unwrap(), 0);
    });
    let mut link = Link::open(None, Some(address), "test").unwrap();
    let error = link
        .ask(Body::StatePull(StatePull {}), Duration::from_millis(100))
        .unwrap_err();
    assert!(error.contains("no answer"), "{error}");
    drop(link);
    server.join().unwrap();
}

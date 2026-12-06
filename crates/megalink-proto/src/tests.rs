use crate::*;
use prost::Message;

fn hello() -> Envelope {
    Envelope::new(7, Body::Hello(Hello { version: VERSION, caps: CAP_MIRROR | CAP_KEYS, client: "test".into() }))
}

#[test]
fn messages_survive_split_and_joined_reads() {
    let a = hello();
    let b = Envelope::new(8, Body::Key(Key { name: "enter".into(), action: KeyAction::Down as i32 }));
    let mut wire = a.to_wire().unwrap();
    wire.extend(b.to_wire().unwrap());
    for cut in 0..wire.len() {
        let mut r = Reader::new();
        r.push(&wire[..cut]);
        let mut got = Vec::new();
        while let Some(m) = r.next_message().unwrap() {
            got.push(m);
        }
        r.push(&wire[cut..]);
        while let Some(m) = r.next_message().unwrap() {
            got.push(m);
        }
        assert_eq!(got, vec![a.clone(), b.clone()], "cut at {cut}");
    }
}

#[test]
fn oversized_length_is_refused_before_buffering() {
    let mut r = Reader::new();
    r.push(&((MAX_MESSAGE as u32) + 1).to_le_bytes());
    assert!(matches!(r.next_message(), Err(ProtoError::TooLarge(_))));
    r.push(&hello().to_wire().unwrap());
    assert!(matches!(r.next_message(), Err(ProtoError::TooLarge(_))));
    let big = Envelope::new(1, Body::Text(Text { available: true, seq: 1, text: "x".repeat(MAX_MESSAGE) }));
    assert!(matches!(big.to_wire(), Err(ProtoError::TooLarge(_))));
}

#[test]
fn many_tiny_messages_parse_in_linear_time() {
    let mut r = Reader::new();
    r.push(&[0u8; 4 * 200_000]);
    let t = std::time::Instant::now();
    let mut n = 0;
    while let Some(m) = r.next_message().unwrap() {
        assert_eq!(m, Envelope::default());
        n += 1;
    }
    assert_eq!(n, 200_000);
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn unknown_fields_and_bodies_from_newer_peers_are_skipped() {
    let mut payload = hello().encode_to_vec();
    payload.extend([0xA8, 0x1F, 0x01]);
    let decoded = Envelope::decode(payload.as_slice()).unwrap();
    assert_eq!(decoded, hello());

    let unknown_body = [0x08, 0x05, 0xFA, 0x0F, 0x00];
    let decoded = Envelope::decode(unknown_body.as_slice()).unwrap();
    assert_eq!(decoded.id, 5);
    assert_eq!(decoded.body, None);
}

#[test]
fn unknown_enum_values_decode_as_raw_numbers() {
    let k = Key { name: "x".into(), action: 99 };
    let back = Key::decode(k.encode_to_vec().as_slice()).unwrap();
    assert_eq!(back.action, 99);
    assert!(KeyAction::try_from(back.action).is_err());
}

fn noise(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn frames_round_trip_through_random_changes() {
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut fb = vec![0u8; FRAME_BYTES];
    for (i, b) in fb.iter_mut().enumerate() {
        *b = (i / ROW_BYTES) as u8;
    }
    let mut enc = Encoder::new();
    let mut dec = Decoder::new();
    for step in 0..200 {
        if step == 120 {
            enc.reset();
        }
        let rows = noise(&mut seed) % 6;
        for _ in 0..rows {
            let y = (noise(&mut seed) as usize) % HEIGHT;
            let x = (noise(&mut seed) as usize) % ROW_BYTES;
            fb[y * ROW_BYTES + x] = noise(&mut seed) as u8;
        }
        match enc.update(&fb) {
            Some(u) => {
                let wire = Envelope::new(0, Body::Frame(u)).to_wire().unwrap();
                let mut r = Reader::new();
                r.push(&wire);
                let Some(Body::Frame(u)) = r.next_message().unwrap().unwrap().body else { panic!() };
                dec.apply(&u).unwrap();
            }
            None => assert!(step > 0),
        }
        assert_eq!(dec.frame(), &fb[..], "step {step}");
    }
}

#[test]
fn unchanged_frame_sends_nothing_and_small_change_is_small() {
    let fb = vec![0x5Au8; FRAME_BYTES];
    let mut enc = Encoder::new();
    let key = enc.update(&fb).unwrap();
    assert!(key.keyframe);
    assert!(enc.update(&fb).is_none());
    let mut fb2 = fb.clone();
    for b in &mut fb2[40 * ROW_BYTES..76 * ROW_BYTES] {
        *b = 0xFF;
    }
    let d = enc.update(&fb2).unwrap();
    assert!(!d.keyframe);
    assert_eq!(d.runs, vec![RowRun { y: 40, n: 36 }]);
    assert!(d.data.len() < 1024, "36 changed rows took {} bytes", d.data.len());
}

#[test]
fn decoder_rejects_bad_updates_without_damage() {
    let mut dec = Decoder::new();
    let delta = FrameUpdate { seq: 1, keyframe: false, runs: vec![RowRun { y: 0, n: 1 }], data: vec![] };
    assert!(dec.apply(&delta).is_err());

    let mut enc = Encoder::new();
    let fb = vec![1u8; FRAME_BYTES];
    dec.apply(&enc.update(&fb).unwrap()).unwrap();
    let before = dec.frame().to_vec();

    let bad = [
        FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: 169, n: 2 }], data: vec![0] },
        FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: 5, n: 1 }, RowRun { y: 3, n: 1 }], data: vec![0] },
        FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: 5, n: 0 }], data: vec![] },
        FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: u32::MAX, n: u32::MAX }], data: vec![] },
        FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: 0, n: 1 }], data: vec![0xFF; 7] },
        FrameUpdate {
            seq: 2,
            keyframe: false,
            runs: vec![RowRun { y: 0, n: 2 }],
            data: lz4_flex::block::compress(&[0u8; ROW_BYTES]),
        },
    ];
    for u in &bad {
        assert!(dec.apply(u).is_err(), "{:?}", u.runs);
        assert_eq!(dec.frame(), &before[..]);
    }

    let bad_key = FrameUpdate { seq: 9, keyframe: true, runs: vec![RowRun { y: 0, n: HEIGHT as u32 }], data: vec![0xFF; 9] };
    assert!(dec.apply(&bad_key).is_err());
    assert_eq!(dec.frame(), &before[..]);
    let wrap = FrameUpdate { seq: 2, keyframe: false, runs: vec![RowRun { y: u32::MAX, n: 1 }], data: vec![] };
    assert!(dec.apply(&wrap).is_err());
}

#[test]
fn repeated_or_skipped_deltas_are_refused() {
    let mut enc = Encoder::new();
    let mut dec = Decoder::new();
    let mut fb = vec![0u8; FRAME_BYTES];
    dec.apply(&enc.update(&fb).unwrap()).unwrap();
    fb[0] = 1;
    let d1 = enc.update(&fb).unwrap();
    fb[ROW_BYTES * 3] = 2;
    let d2 = enc.update(&fb).unwrap();
    assert!(dec.apply(&d2).is_err(), "skipped d1");
    dec.apply(&d1).unwrap();
    assert!(dec.apply(&d1).is_err(), "repeated d1");
    dec.apply(&d2).unwrap();
    assert_eq!(dec.frame(), &fb[..]);
}

#[test]
#[ignore]
fn bench_codec() {
    let mut fb = vec![0u8; FRAME_BYTES];
    for (i, b) in fb.iter_mut().enumerate() {
        *b = ((i / 7) % 5) as u8 * 40;
    }
    let mut enc = Encoder::new();
    let mut dec = Decoder::new();
    let n = 300;
    let t = std::time::Instant::now();
    let mut bytes = 0;
    for _ in 0..n {
        enc.reset();
        let u = enc.update(&fb).unwrap();
        bytes = u.data.len();
        dec.apply(&u).unwrap();
    }
    let key = t.elapsed() / n;
    let t = std::time::Instant::now();
    let mut small = 0;
    for i in 0..n {
        for b in &mut fb[56 * ROW_BYTES..118 * ROW_BYTES] {
            *b = b.wrapping_add(1 + (i % 3) as u8);
        }
        let u = enc.update(&fb).unwrap();
        small = u.data.len();
        dec.apply(&u).unwrap();
    }
    let delta = t.elapsed() / n;
    println!("keyframe: {key:?} encode+decode, {bytes} B; 62-row change: {delta:?}, {small} B");
}

#[test]
fn engine_messages_round_trip() {
    let bodies = [
        Body::EngineCall(EngineCall { engine: "power".into(), data: vec![1, 2, 3], control: true }),
        Body::EngineReply(EngineReply { data: vec![4] }),
        Body::EngineWatch(EngineWatch { engine: "power".into() }),
        Body::EngineEvent(EngineEvent { engine: "power".into(), data: vec![5, 6] }),
        Body::EnginesPull(EnginesPull {}),
        Body::Engines(Engines { names: vec!["power".into(), "wifi".into()] }),
    ];
    for (id, body) in bodies.into_iter().enumerate() {
        let sent = Envelope::new(id as u32, body);
        let mut r = Reader::new();
        r.push(&sent.to_wire().unwrap());
        assert_eq!(r.next_message().unwrap(), Some(sent));
    }
}

#[test]
fn welcome_without_a_session_grant_does_not_imply_control() {
    use prost::Message;

    let welcome = Welcome::decode(&[8, 1, 16, 31][..]).unwrap();
    assert_eq!(welcome.caps, 31);
    assert_eq!(welcome.access(), SessionAccess::Unreported);
}

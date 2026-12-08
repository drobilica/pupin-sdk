use prost::Message;
use pupin_engine::api::{power, test};

#[test]
fn test_engine_v1_payloads() {
    assert_eq!(test::NAME, "test");
    let ping = [0x0a, 0x00];
    let get = [0x12, 0x00];
    let set = [0x1a, 0x02, 0x08, 0x2a];
    assert_eq!(test::call(test::Op::Ping(test::Ping {})), ping);
    assert_eq!(test::call(test::Op::Get(test::Get {})), get);
    assert_eq!(test::call(test::Op::Set(test::Set { value: 42 })), set);
    assert_eq!(
        test::decode(&set),
        Some(test::Op::Set(test::Set { value: 42 }))
    );
    assert!(!test::needs_control(&ping));
    assert!(!test::needs_control(&get));
    assert!(test::needs_control(&set));
    let reply = [0x0a, 0x04, b'p', b'o', b'n', b'g', 0x10, 0x2a];
    assert_eq!(
        test::Reply::decode(reply.as_slice()).unwrap(),
        test::Reply {
            pong: "pong".into(),
            value: 42
        }
    );
    assert_eq!(
        test::Reply::decode(reply.as_slice())
            .unwrap()
            .encode_to_vec(),
        reply
    );
    let event = [0x08, 0x2a, 0x10, 0x01];
    assert_eq!(
        test::Event::decode(event.as_slice()).unwrap(),
        test::Event {
            value: 42,
            job_done: true
        }
    );
    assert_eq!(
        test::Event::decode(event.as_slice())
            .unwrap()
            .encode_to_vec(),
        event
    );
}

#[test]
fn power_v1_read_and_legacy_battery_payload() {
    assert_eq!(power::NAME, "power");
    let get = [0x0a, 0x00];
    assert_eq!(power::call(power::Op::Get(power::Get {})), get);
    assert_eq!(power::decode(&get), Some(power::Op::Get(power::Get {})));
    assert!(!power::needs_control(&get));
    let legacy = [
        0x08, 0x60, 0x12, 0x0b, b'D', b'i', b's', b'c', b'h', b'a', b'r', b'g', b'i', b'n', b'g',
    ];
    let battery = power::Battery::decode(legacy.as_slice()).unwrap();
    assert_eq!(battery.pct, 96);
    assert_eq!(battery.status, "Discharging");
    assert_eq!(battery.voltage_mv, None);
    assert!(!battery.external_power());
    assert_eq!(battery.encode_to_vec(), legacy);
}

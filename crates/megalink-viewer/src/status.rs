use std::net::SocketAddr;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Unknown,
    Disconnected,
    Available,
    Connected,
    Active,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Disconnected => "Disconnected",
            Self::Available => "Available",
            Self::Connected => "Connected",
            Self::Active => "In use",
        }
    }
}

#[derive(Default)]
pub struct Status {
    pub bt: State,
    pub ble: State,
    pub wifi: State,
    pub usb: State,
    pub usb_serial: Option<String>,
    pub bluetooth_paired: bool,
    wake_advertisement: Option<Instant>,
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("timeout")
        .args(["2", program])
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn usb(serial: Option<&str>) -> (State, Option<String>) {
    let Some(devices) = output("adb", &["devices", "-l"]) else {
        return (State::Unknown, None);
    };
    usb_devices(&devices, serial)
}

fn usb_devices(devices: &str, serial: Option<&str>) -> (State, Option<String>) {
    let mut matching = devices.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let id = fields.next()?;
        let state = fields.next()?;
        if !serial.map_or_else(|| id.starts_with("pupin-"), |serial| id == serial)
            || !fields.any(|field| field.starts_with("usb:"))
        {
            return None;
        }
        Some((id, state))
    });
    match (matching.next(), matching.next()) {
        (Some((serial, "device")), None) => (State::Connected, Some(serial.into())),
        (Some(_), None) => (State::Available, None),
        (None, _) => (State::Disconnected, None),
        _ => (State::Unknown, None),
    }
}

fn bluetooth(mac: Option<&str>) -> (State, State, Option<String>) {
    let Some(paired) = output("bluetoothctl", &["devices", "Paired"]) else {
        return (State::Unknown, State::Unknown, None);
    };
    let mut candidates = paired.lines().filter_map(|line| {
        let (address, name) = line.strip_prefix("Device ")?.split_once(' ')?;
        mac.map_or(name == "pupin-zero", |mac| {
            address.eq_ignore_ascii_case(mac)
        })
        .then_some(address)
    });
    let address = match (candidates.next(), candidates.next(), mac) {
        (_, _, Some(address)) => address,
        (Some(address), None, None) => address,
        _ => return (State::Unknown, State::Unknown, None),
    };
    let Some(info) = output("bluetoothctl", &["info", address]) else {
        return (State::Unknown, State::Unknown, None);
    };
    let paired = info.contains("Paired: yes").then(|| address.to_owned());
    if !info.contains("Connected: yes") {
        return (State::Disconnected, State::Disconnected, paired);
    }
    let Some(connections) = output("hcitool", &["con"]) else {
        return (State::Unknown, State::Unknown, paired);
    };
    let mut bt = State::Disconnected;
    let mut ble = State::Disconnected;
    for line in connections.lines() {
        let mut fields = line.split_whitespace().skip(1);
        let (Some(kind), Some(peer)) = (fields.next(), fields.next()) else {
            continue;
        };
        if peer.eq_ignore_ascii_case(address) {
            match kind {
                "ACL" => bt = State::Connected,
                "LE" => ble = State::Connected,
                _ => {}
            }
        }
    }
    if bt == State::Disconnected && ble == State::Disconnected {
        return (State::Unknown, State::Unknown, paired);
    }
    (bt, ble, paired)
}

fn wifi(address: Option<&str>) -> State {
    let Some(address) = address.and_then(|value| value.parse::<SocketAddr>().ok()) else {
        return State::Unknown;
    };
    if output("ss", &["-Htn", "state", "established"]).is_some_and(|sockets| {
        sockets.lines().any(|line| {
            line.split_whitespace()
                .nth(3)
                .and_then(|peer| peer.parse::<SocketAddr>().ok())
                == Some(address)
        })
    }) {
        return State::Connected;
    }
    let Some(neighbors) = output("ip", &["neigh", "show", "to", &address.ip().to_string()]) else {
        return State::Unknown;
    };
    if neighbors.lines().any(|line| {
        line.split_whitespace()
            .any(|field| matches!(field, "REACHABLE" | "PERMANENT"))
    }) {
        State::Available
    } else {
        State::Unknown
    }
}

impl Status {
    pub fn read(serial: Option<&str>, wifi_address: Option<&str>, mac: Option<&str>) -> Self {
        let (usb, usb_serial) = usb(serial);
        let (bt, ble, bonded_mac) = bluetooth(mac);
        let wake_advertisement = bonded_mac
            .as_deref()
            .and_then(crate::wake_advertisement::observe);
        Self {
            bt,
            ble,
            wifi: wifi(wifi_address),
            usb,
            usb_serial,
            bluetooth_paired: bonded_mac.is_some(),
            wake_advertisement,
        }
    }

    pub fn wake_advertised(&self) -> bool {
        self.wake_advertisement
            .is_some_and(|seen| seen.elapsed() < Duration::from_secs(12))
    }

    pub fn entries(&self) -> [(&'static str, State); 4] {
        [
            ("BT", self.bt),
            ("BLE", self.ble),
            ("Wi-Fi", self.wifi),
            ("USB", self.usb),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_advertisement_expires_independently_of_the_ble_connection() {
        let mut status = Status {
            ble: State::Connected,
            wake_advertisement: Some(Instant::now()),
            ..Status::default()
        };
        assert!(status.wake_advertised());
        status.wake_advertisement = Some(Instant::now() - Duration::from_secs(13));
        assert!(!status.wake_advertised());
        assert_eq!(status.ble, State::Connected);
    }

    #[test]
    fn only_physical_adb_for_the_selected_cardputer_counts_as_usb() {
        let list = "pupin-a device usb:1-10\npupin-b offline usb:2-1\n10.10.2.134:5555 device transport_id:8\n";
        assert_eq!(usb_devices(list, None), (State::Unknown, None));
        assert_eq!(
            usb_devices(list, Some("pupin-a")),
            (State::Connected, Some("pupin-a".into()))
        );
        assert_eq!(usb_devices(list, Some("pupin-b")), (State::Available, None));
        assert_eq!(
            usb_devices(list, Some("10.10.2.134:5555")),
            (State::Disconnected, None)
        );
    }
}

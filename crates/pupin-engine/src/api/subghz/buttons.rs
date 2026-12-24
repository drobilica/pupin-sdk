//! Device and channel fields for supported fixed-code families.
pub fn remote_button(proto: &str, bits: u32, key: u64) -> Option<(String, String)> {
    if !(1..=64).contains(&bits) || key.leading_zeros() < 64 - bits {
        return None;
    }
    let pair = match (proto, bits) {
        ("Princeton" | "EV1527" | "KeyFinder", 24) => {
            let label = match key & 15 {
                8 => "A".into(),
                4 => "B".into(),
                2 => "C".into(),
                1 => "D".into(),
                n => format!("Button {n:X}"),
            };
            (
                format!("{}-{:05x}", proto.to_ascii_lowercase(), key >> 4),
                label,
            )
        }
        ("Clemsa", 18) => (
            format!("clemsa-{:04x}", key >> 2),
            format!("Button {}", key & 3),
        ),
        ("Holtek_HT12X", 12) => (
            format!("ht12-{:02x}", key >> 4),
            format!("Button {:X}", key & 15),
        ),
        ("Ansonic", 12) => (
            format!("ansonic-{:03x}", key & !6),
            format!("Button {}", (key >> 1) & 3),
        ),
        ("GateTX", 24) => {
            let code = key.reverse_bits() >> 40;
            (
                format!("gatetx-{:06x}", code & !(15 << 16)),
                format!("Button {:X}", (code >> 16) & 15),
            )
        }
        ("Dooya", 40) => {
            let action = match key & 255 {
                0x11 => "Up long",
                0x1e => "Up short",
                0x33 => "Down long",
                0x3c => "Down short",
                0x55 => "Stop",
                0x79 => "Up+Down",
                0x80 => "Up+Stop",
                0x81 => "Down+Stop",
                0xcc => "P2",
                _ => return None,
            };
            (format!("dooya-{:08x}", key >> 8), action.into())
        }
        ("Intertechno_V3", 32) => {
            let unit = if key & 32 != 0 {
                "all".into()
            } else {
                format!("{}", (!key & 15) + 1)
            };
            (
                format!("it-{:07x}-{unit}", key >> 6),
                if key & 16 != 0 { "On" } else { "Off" }.into(),
            )
        }
        ("Nord ICE", 33) => (
            format!("nord-{:07x}", (key >> 15) << 9 | (key & 511)),
            format!("Button {:02X}", (key >> 9) & 63),
        ),
        ("Feron", 32) => (
            format!("feron-{:04x}", key >> 16),
            format!("Command {:04X}", key & 65535),
        ),
        ("Hollarm", 42) => (
            format!("hollarm-{:07x}", key >> 16),
            format!("Button {:X}", (key >> 8) & 15),
        ),
        _ => return None,
    };
    Some(pair)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_matching_device_and_channel_share_buttons() {
        for (p, b, k, button, device) in [
            ("Clemsa", 18, 1234, 1, 4),
            ("Holtek_HT12X", 12, 1234, 2, 16),
            ("Ansonic", 12, 1234, 2, 8),
            ("GateTX", 24, 1234, 16, 256),
            ("Dooya", 40, 0x1234560111, 0x44, 0x100),
            ("Intertechno_V3", 32, 0x12345601, 16, 1),
            ("Princeton", 24, 0x123451, 3, 16),
            ("KeyFinder", 24, 0x123451, 3, 16),
            ("Nord ICE", 33, 0x1abcd, 512, 1),
            ("Feron", 32, 0x12340001, 2, 65536),
            ("Hollarm", 42, 0x12340100, 512, 65536),
        ] {
            let (id, action) = remote_button(p, b, k).unwrap();
            let (other, next) = remote_button(p, b, k ^ button).unwrap();
            assert_eq!(id, other);
            assert_ne!(action, next);
            assert_ne!(id, remote_button(p, b, k ^ device).unwrap().0);
            assert!(remote_button(p, b - 1, k).is_none());
        }
        assert!(remote_button("RAW", 24, 1).is_none());
        assert!(remote_button("Princeton", 24, 1 << 24).is_none());
    }
}

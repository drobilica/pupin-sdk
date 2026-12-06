use pupin_gfx::{Key, input::map_key};

/// Evdev code and modifiers that make the device keyboard produce `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub code: u16,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Chord {
    /// The modifier codes this chord holds.
    pub fn mods(&self) -> impl Iterator<Item = u16> {
        [(self.shift, SHIFT), (self.ctrl, CTRL), (self.alt, ALT)]
            .into_iter()
            .filter(|m| m.0)
            .map(|m| m.1)
    }
}

pub const SHIFT: u16 = 42;
pub const CTRL: u16 = 29;
pub const ALT: u16 = 56;
pub const TAB: u16 = 15;

pub fn chord(k: Key) -> Option<Chord> {
    let find = |want: Key| {
        (0..2)
            .flat_map(|s| (1u16..256).map(move |c| (c, s == 1)))
            .find(|&(c, shift)| map_key(c, shift) == Some(want))
    };
    let plain = |code, shift| {
        Some(Chord {
            code,
            shift,
            ctrl: false,
            alt: false,
        })
    };
    match k {
        Key::Tab => plain(TAB, false),
        Key::Lock => None,
        Key::Ctrl(c) => find(Key::Char(c)).map(|(code, shift)| Chord {
            code,
            shift,
            ctrl: true,
            alt: false,
        }),
        Key::Alt(c) => find(Key::Char(c)).map(|(code, shift)| Chord {
            code,
            shift,
            ctrl: false,
            alt: true,
        }),
        k => find(k).and_then(|(code, shift)| plain(code, shift)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_the_device_makes_has_a_chord_that_makes_it_again() {
        for shift in [false, true] {
            for code in 1u16..256 {
                let Some(k) = map_key(code, shift) else {
                    continue;
                };
                let c = chord(k).unwrap_or_else(|| panic!("{k:?}"));
                assert_eq!(
                    map_key(c.code, c.shift),
                    Some(k),
                    "{k:?} from {code}/{shift}"
                );
            }
        }
        assert_eq!(chord(Key::Tab).unwrap().code, TAB);
        let c = chord(Key::Ctrl('c')).unwrap();
        assert!(c.ctrl && !c.alt && map_key(c.code, c.shift) == Some(Key::Char('c')));
        assert_eq!(chord(Key::Lock), None);
    }
}

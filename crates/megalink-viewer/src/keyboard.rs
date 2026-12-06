use minifb::Key;

pub const ROWS: [[&str; 11]; 4] = [
    ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "back"],
    ["Sym", "q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
    ["tab", "a", "s", "d", "f", "g", "h", "j", "k", "l", "enter"],
    [
        "Fn", "Ctrl", "Alt", "z", "x", "c", "v", "b", "n", "m", "space",
    ],
];

#[derive(Default)]
pub struct Modifiers {
    layer: Option<&'static str>,
}

impl Modifiers {
    pub fn layer(&self) -> Option<&'static str> {
        self.layer
    }

    pub fn apply(&mut self, key: &str) -> Option<String> {
        for modifier in ["Fn", "Sym", "Shift", "Ctrl", "Alt"] {
            if key == modifier {
                self.layer = (self.layer != Some(modifier)).then_some(modifier);
                return None;
            }
        }
        let layer = self.layer.take();
        if let Some("Shift" | "Ctrl" | "Alt") = layer
            && let Some(c) = key
                .chars()
                .next()
                .filter(|c| key.len() == 1 && c.is_ascii_alphabetic())
        {
            return Some(match layer.unwrap() {
                "Shift" => format!("char:{}", c.to_ascii_uppercase()),
                "Ctrl" => format!("ctrl:{c}"),
                _ => format!("alt:{c}"),
            });
        }
        if layer == Some("Sym")
            && let Some(i) = "1234567890".find(key).filter(|_| key.len() == 1)
        {
            return Some(format!("char:{}", b"!@#$%^&*()"[i] as char));
        }
        let key = match (layer, key) {
            (Some("Fn"), "f") => "up",
            (Some("Fn"), "x") => "down",
            (Some("Fn"), "z") => "left",
            (Some("Fn"), "c") => "right",
            (Some("Fn"), "h") => "help",
            (Some("Fn"), "1") => "brightness-down",
            (Some("Fn"), "2") => "brightness-up",
            (Some("Fn"), "7") => "mute",
            (Some("Fn"), "8") => "volume-down",
            (Some("Fn"), "9") => "volume-up",
            (Some("Sym"), "e") => "_",
            (Some("Sym"), "r") => "-",
            (Some("Sym"), "t") => "+",
            (Some("Sym"), "y") => "=",
            (_, key) => key,
        };
        if key.len() == 1 {
            Some(format!("char:{key}"))
        } else if key == "space" {
            Some("char: ".into())
        } else {
            Some(key.into())
        }
    }
}

pub fn physical(key: Key, shift: bool, ctrl: bool, alt: bool) -> Option<String> {
    const LETTERS: [Key; 26] = [
        Key::A,
        Key::B,
        Key::C,
        Key::D,
        Key::E,
        Key::F,
        Key::G,
        Key::H,
        Key::I,
        Key::J,
        Key::K,
        Key::L,
        Key::M,
        Key::N,
        Key::O,
        Key::P,
        Key::Q,
        Key::R,
        Key::S,
        Key::T,
        Key::U,
        Key::V,
        Key::W,
        Key::X,
        Key::Y,
        Key::Z,
    ];
    const DIGITS: [Key; 10] = [
        Key::Key0,
        Key::Key1,
        Key::Key2,
        Key::Key3,
        Key::Key4,
        Key::Key5,
        Key::Key6,
        Key::Key7,
        Key::Key8,
        Key::Key9,
    ];
    if let Some(i) = LETTERS.iter().position(|letter| *letter == key) {
        let letter = (b'a' + i as u8) as char;
        return Some(if ctrl {
            format!("ctrl:{letter}")
        } else if alt {
            format!("alt:{letter}")
        } else {
            format!(
                "char:{}",
                if shift {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                }
            )
        });
    }
    if let Some(i) = DIGITS.iter().position(|digit| *digit == key) {
        let digit = if shift {
            b")!@#$%^&*("[i]
        } else {
            b'0' + i as u8
        };
        return Some(format!("char:{}", digit as char));
    }
    let name = match key {
        Key::Up => "up",
        Key::Down => "down",
        Key::Left => "left",
        Key::Right => "right",
        Key::PageUp => "page-up",
        Key::PageDown => "page-down",
        Key::Enter | Key::NumPadEnter => "enter",
        Key::Escape => "esc",
        Key::Backspace | Key::Delete => "back",
        Key::Tab => "tab",
        Key::F1 => "help",
        Key::Space => "char: ",
        Key::Minus => {
            if shift {
                "char:_"
            } else {
                "char:-"
            }
        }
        Key::Equal => {
            if shift {
                "char:+"
            } else {
                "char:="
            }
        }
        Key::Comma => {
            if shift {
                "char:<"
            } else {
                "char:,"
            }
        }
        Key::Period => {
            if shift {
                "char:>"
            } else {
                "char:."
            }
        }
        Key::Slash => {
            if shift {
                "char:?"
            } else {
                "char:/"
            }
        }
        Key::Semicolon => {
            if shift {
                "char::"
            } else {
                "char:;"
            }
        }
        Key::Apostrophe => {
            if shift {
                "char:\""
            } else {
                "char:'"
            }
        }
        Key::Backslash => {
            if shift {
                "char:|"
            } else {
                "char:\\"
            }
        }
        Key::LeftBracket => {
            if shift {
                "char:{"
            } else {
                "char:["
            }
        }
        Key::RightBracket => {
            if shift {
                "char:}"
            } else {
                "char:]"
            }
        }
        Key::Backquote => {
            if shift {
                "char:~"
            } else {
                "char:`"
            }
        }
        _ => return None,
    };
    Some(name.into())
}

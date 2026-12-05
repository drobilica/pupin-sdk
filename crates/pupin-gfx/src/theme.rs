//! Themes are data: one layout, different colours and focus styles. The system theme is the
//! display engine's choice; pupinUI and the owner's apps draw with nothing else.

use crate::gfx::Rgb;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Outline,
    Fill,
}

pub struct Theme {
    pub name: &'static str,
    pub bg: Rgb,
    pub bar: Rgb,
    pub panel: Rgb,
    pub rule: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub live: Rgb,
    pub low: Rgb,
    pub hero: Rgb,
    pub tx: Rgb,
    pub focus: Focus,
    pub radius: i32,
    pub sel_bg: Rgb,
    pub sel_fg: Rgb,
    pub sel_dim: Rgb,
    pub sel_live: Rgb,
    pub key_chip: Option<(Rgb, Rgb)>,
    pub soft_outline: Option<Rgb>,
    pub on_badge: Rgb,
    pub ramp: [Rgb; 5],
}

const fn c(v: u32) -> Rgb {
    Rgb::hex(v)
}

pub const THEMES: [Theme; 2] = [
    Theme {
        name: "Instrument",
        bg: c(0x0B0E11),
        bar: c(0x12161B),
        panel: c(0x141920),
        rule: c(0x2A323B),
        text: c(0xE8ECEF),
        dim: c(0x9AA4AE),
        accent: c(0xF5A524),
        live: c(0x3CC8E0),
        low: c(0x2C6E7A),
        hero: c(0xF5A524),
        tx: c(0xFF6B5E),
        focus: Focus::Outline,
        radius: 3,
        sel_bg: c(0x1E242B),
        sel_fg: c(0xE8ECEF),
        sel_dim: c(0x9AA4AE),
        sel_live: c(0x3CC8E0),
        key_chip: None,
        soft_outline: None,
        on_badge: c(0x0B0E11),
        ramp: [c(0x0B0E11), c(0x123B4A), c(0x1A6273), c(0x3CC8E0), c(0xF5A524)],
    },
    Theme {
        name: "Console",
        bg: c(0x080B07),
        bar: c(0x0D120B),
        panel: c(0x0D120B),
        rule: c(0x26331F),
        text: c(0xC9DDB4),
        dim: c(0x7C9468),
        accent: c(0xB5E13A),
        live: c(0xB5E13A),
        low: c(0x34452A),
        hero: c(0xF4F9E8),
        tx: c(0xFF6B5E),
        focus: Focus::Fill,
        radius: 0,
        sel_bg: c(0xB5E13A),
        sel_fg: c(0x0B1206),
        sel_dim: c(0x2E3D1A),
        sel_live: c(0x0B1206),
        key_chip: Some((c(0x26331F), c(0xC9DDB4))),
        soft_outline: Some(c(0xB5E13A)),
        on_badge: c(0x0B1206),
        ramp: [c(0x080B07), c(0x1A2614), c(0x34502A), c(0x7FA34A), c(0xDDF59A)],
    },
];

/// The theme called `name` (case ignored), if there is one.
pub fn by_name(name: &str) -> Option<usize> {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name.trim()))
}

/// Where the display engine keeps its settings; its `theme:` line is the system theme.
pub const SYSTEM_FILE: &str = "/var/lib/pupin-system/display.conf";
pub const DEFAULT: &str = "Console";

/// The `theme:` line of a display engine settings file.
pub fn theme_line(conf: &str) -> Option<&str> {
    conf.lines().find_map(|l| l.strip_prefix("theme:")).map(str::trim)
}

fn named(name: Option<&str>) -> &'static Theme {
    let default = by_name(DEFAULT).unwrap_or(0);
    &THEMES[name.and_then(by_name).unwrap_or(default)]
}

fn from_file(file: &Path) -> &'static Theme {
    let conf = std::fs::read_to_string(file).unwrap_or_default();
    named(theme_line(&conf))
}

/// The system theme, read once when an app starts: `$PUPIN_THEME` when it names a theme, else
/// the display engine's choice, else [`DEFAULT`].
pub fn system() -> &'static Theme {
    match std::env::var("PUPIN_THEME").ok().and_then(|name| by_name(&name)) {
        Some(i) => &THEMES[i],
        None => from_file(Path::new(SYSTEM_FILE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_line_names_the_system_theme() {
        assert_eq!(theme_line("brightness: 60\ntheme:  Instrument \n"), Some("Instrument"));
        assert_eq!(named(Some("instrument")).name, "Instrument");
        assert_eq!(named(Some("Neon")).name, DEFAULT, "unknown names fall back");
        assert_eq!(from_file(Path::new("/nonexistent/display.conf")).name, DEFAULT);
    }

    #[test]
    fn the_engine_file_sets_the_theme() {
        let file = std::env::temp_dir().join(format!("pupin-gfx-display-{}.conf", std::process::id()));
        std::fs::write(&file, "brightness: 60\ntheme: Instrument\n").unwrap();
        let theme = from_file(&file).name;
        std::fs::remove_file(&file).unwrap();
        assert_eq!(theme, "Instrument");
    }
}

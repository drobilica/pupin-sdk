use crate::keyboard::ROWS;
use megalink_proto::{HEIGHT, WIDTH};
use std::fs::File;
use std::io;
use std::path::Path;

const CONTROL_HEIGHT: usize = 22;
const CONTROLS: [(&str, &str); 7] = [
    ("Esc", "esc"),
    ("Up", "up"),
    ("Down", "down"),
    ("Left", "left"),
    ("Right", "right"),
    ("Enter", "enter"),
    ("Tab", "tab"),
];

#[derive(Clone, Copy, Default)]
pub enum Style {
    #[default]
    Compact,
    Handheld,
    Rail,
    Split,
    Wide,
}

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Handheld => "Handheld",
            Self::Rail => "Edge rail",
            Self::Split => "Split bench",
            Self::Wide => "Wide bench",
        }
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn contains(self, x: usize, y: usize) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

#[derive(Clone, Copy)]
pub enum Lamp {
    Usb,
    System,
    Charge,
}

#[derive(Default)]
pub struct Indicators {
    pub usb: bool,
    pub system: bool,
    pub charging: u8,
    pub sym: bool,
    pub shift: bool,
    pub function: bool,
}

pub struct Layout {
    width: usize,
    height: usize,
    origin: (usize, usize),
    photo_scale: Option<usize>,
    background: Vec<u32>,
    buttons: Vec<(Rect, &'static str)>,
    lamps: Vec<(Lamp, Rect)>,
}

impl Layout {
    pub fn open(photo: Option<&Path>, simulate_indicators: bool, style: Style) -> io::Result<Self> {
        if let Some(photo) = photo {
            return Self::load_photo(photo);
        }

        let (size, origin, keyboard, background, controls) = match style {
            Style::Compact => (
                (WIDTH, HEIGHT + CONTROL_HEIGHT + 4 * 19 + 6),
                (0, 0),
                (0, HEIGHT + CONTROL_HEIGHT),
                0x191c24,
                (0, HEIGHT, 45, 20, 7),
            ),
            Style::Handheld => (
                (352, 323),
                (16, 30),
                (16, 238),
                0x222a20,
                (16, 207, 45, 26, 7),
            ),
            Style::Rail => (
                (563, 287),
                (55, 12),
                (55, 200),
                0x171c23,
                (399, 41, 76, 34, 2),
            ),
            Style::Split => (
                (587, 302),
                (83, 20),
                (83, 207),
                0x202824,
                (421, 57, 52, 34, 3),
            ),
            Style::Wide => (
                (704, 242),
                (46, 34),
                (375, 118),
                0x1b2735,
                (375, 78, 46, 27, 7),
            ),
        };
        let mut layout = Self {
            width: size.0,
            height: size.1,
            origin,
            photo_scale: None,
            background: vec![background; size.0 * size.1],
            buttons: Vec::new(),
            lamps: Vec::new(),
        };
        let mut pixels = pupin_gfx::Canvas::new();
        let (x, y) = origin;
        if !matches!(style, Style::Compact) {
            layout.fill(
                Rect {
                    x: x - 4,
                    y: y - 4,
                    w: WIDTH + 8,
                    h: HEIGHT + 8,
                },
                0x0b1215,
            );
        }
        layout.fill(
            Rect {
                x,
                y,
                w: WIDTH,
                h: HEIGHT,
            },
            0,
        );
        let key_color = match style {
            Style::Compact => 0x2d3747,
            Style::Handheld => {
                layout.label(&mut pixels, 16, 8, "PUPIN", 0xbad1b5);
                0x384b33
            }
            Style::Rail => {
                layout.fill(
                    Rect {
                        x: 392,
                        y: 12,
                        w: 160,
                        h: 264,
                    },
                    0x222c37,
                );
                layout.label(&mut pixels, 405, 19, "Navigation", 0xe0edf3);
                0x334353
            }
            Style::Split => {
                layout.fill(
                    Rect {
                        x: 8,
                        y: 16,
                        w: 63,
                        h: 176,
                    },
                    0x2d3a30,
                );
                layout.fill(
                    Rect {
                        x: 416,
                        y: 20,
                        w: 162,
                        h: 272,
                    },
                    0x2d3a30,
                );
                layout.label(&mut pixels, 429, 32, "Controls", 0xe0ecdf);
                0x405445
            }
            Style::Wide => {
                layout.fill(
                    Rect {
                        x: 370,
                        y: 34,
                        w: 325,
                        h: 190,
                    },
                    0x283a4c,
                );
                layout.label(&mut pixels, 379, 53, "Navigation & keyboard", 0xe0edf3);
                0x3b5169
            }
        };
        if simulate_indicators {
            let positions = match style {
                Style::Rail => Some([
                    (16, 48, 8, 59, "USB"),
                    (16, 91, 8, 102, "SYS"),
                    (408, 223, 424, 219, "Charge"),
                ]),
                Style::Split => Some([
                    (17, 51, 15, 66, "Hub"),
                    (17, 108, 15, 123, "CM0"),
                    (432, 225, 448, 221, "Charging"),
                ]),
                Style::Wide => Some([
                    (16, 66, 8, 77, "USB"),
                    (16, 111, 8, 122, "SYS"),
                    (660, 207, 593, 203, "Charge"),
                ]),
                _ => None,
            };
            if let Some(positions) = positions {
                for (kind, (x, y, lx, ly, label)) in [Lamp::Usb, Lamp::System, Lamp::Charge]
                    .into_iter()
                    .zip(positions)
                {
                    layout.fill(
                        Rect {
                            x: x - 2,
                            y: y - 2,
                            w: 13,
                            h: 12,
                        },
                        0x10191c,
                    );
                    layout.lamps.push((kind, Rect { x, y, w: 9, h: 8 }));
                    layout.label(&mut pixels, lx, ly, label, 0xc7d2dc);
                }
            }
        }
        let (cx, cy, cw, ch, columns) = controls;
        for (index, (label, name)) in CONTROLS.into_iter().enumerate() {
            let (col, row) = if matches!(style, Style::Split) {
                [(0, 3), (1, 0), (1, 1), (0, 1), (2, 1), (2, 3), (1, 3)][index]
            } else {
                (index % columns, index / columns)
            };
            let rect = Rect {
                x: cx + col * cw + 1,
                y: cy + row * ch + 1,
                w: cw - 2,
                h: ch - 3,
            };
            layout.button(&mut pixels, rect, label, name, key_color);
        }
        for (row, labels) in ROWS.iter().enumerate() {
            for (col, &name) in labels
                .iter()
                .enumerate()
                .filter(|(_, label)| !label.is_empty())
            {
                let name = if name == "tab" { "Shift" } else { name };
                let label = match name {
                    "enter" => "Ent",
                    "back" => "Bk",
                    "space" => "Spc",
                    "Ctrl" => "Ctl",
                    "Shift" => "Sh",
                    label => label,
                };
                let rect = Rect {
                    x: keyboard.0 + col * WIDTH / 11 + 1,
                    y: keyboard.1 + row * 19 + 3,
                    w: 27,
                    h: 17,
                };
                layout.button(&mut pixels, rect, label, name, key_color);
            }
        }
        Ok(layout)
    }

    fn fill(&mut self, rect: Rect, color: u32) {
        for y in rect.y..rect.y + rect.h {
            self.background[y * self.width + rect.x..y * self.width + rect.x + rect.w].fill(color);
        }
    }

    fn label(
        &mut self,
        pixels: &mut pupin_gfx::Canvas,
        x: usize,
        y: usize,
        text: &str,
        color: u32,
    ) {
        let font = &pupin_gfx::font::fonts().s;
        pixels.clear(pupin_gfx::Rgb(0, 0, 0));
        font.draw(pixels, 0, 0, text, pupin_gfx::Rgb::hex(color));
        for row in 0..font.ch as usize {
            for col in 0..font.width(text) as usize {
                if pixels.px[row * WIDTH + col] != 0 {
                    self.background[(y + row) * self.width + x + col] = color;
                }
            }
        }
    }

    fn button(
        &mut self,
        pixels: &mut pupin_gfx::Canvas,
        rect: Rect,
        label: &str,
        name: &'static str,
        color: u32,
    ) {
        self.fill(rect, color);
        let font = &pupin_gfx::font::fonts().s;
        self.label(
            pixels,
            rect.x + rect.w.saturating_sub(font.width(label) as usize) / 2,
            rect.y + rect.h.saturating_sub(font.ch as usize) / 2,
            label,
            0xebf0f8,
        );
        self.buttons.push((rect, name));
    }

    fn load_photo(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::read_to_string(path.with_extension("txt"))?;
        let values = metadata
            .split_whitespace()
            .map(str::parse::<usize>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?;
        let [x, y, scale] = values.as_slice() else {
            return Err(io::Error::other("photo metadata needs x, y and scale"));
        };
        if *scale == 0 {
            return Err(io::Error::other("photo scale must be positive"));
        }
        let mut decoder = png::Decoder::new(File::open(path)?);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut decode = decoder.read_info().map_err(io::Error::other)?;
        let mut raw = vec![0; decode.output_buffer_size()];
        let info = decode.next_frame(&mut raw).map_err(io::Error::other)?;
        let channels = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            _ => return Err(io::Error::other("photo must be RGB or RGBA")),
        };
        let source_width = info.width as usize;
        let width = source_width / scale;
        let height = info.height as usize / scale;
        let origin = (x / scale, y / scale);
        if width.saturating_sub(origin.0) < WIDTH || height.saturating_sub(origin.1) < HEIGHT {
            return Err(io::Error::other("photo panel lies outside the image"));
        }
        let mut background = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let i = ((y * scale) * source_width + x * scale) * channels;
                background.push(
                    (u32::from(raw[i]) << 16)
                        | (u32::from(raw[i + 1]) << 8)
                        | u32::from(raw[i + 2]),
                );
            }
        }
        for y in origin.1..origin.1 + HEIGHT {
            background[y * width + origin.0..y * width + origin.0 + WIDTH].fill(0);
        }
        Ok(Self {
            width,
            height,
            origin,
            photo_scale: Some(*scale),
            background,
            buttons: Vec::new(),
            lamps: Vec::new(),
        })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn background(&self) -> Vec<u32> {
        self.background.clone()
    }

    pub fn place(&self, pixels: &[u32], output: &mut [u32]) {
        let (x, y) = self.origin;
        for (row, pixels) in pixels.as_chunks::<WIDTH>().0.iter().enumerate() {
            let start = (row + y) * self.width + x;
            output[start..start + WIDTH].copy_from_slice(pixels);
        }
    }

    pub fn lamp_at(&self, x: usize, y: usize) -> Option<Lamp> {
        self.lamps
            .iter()
            .find(|(_, bounds)| bounds.contains(x, y))
            .map(|(lamp, _)| *lamp)
    }

    pub fn paint_indicators(&self, output: &mut [u32], state: &Indicators) {
        let fill = |output: &mut [u32], r: Rect, color| {
            for y in r.y..r.y + r.h {
                output[y * self.width + r.x..y * self.width + r.x + r.w].fill(color);
            }
        };
        for &(kind, bounds) in &self.lamps {
            let color = match kind {
                Lamp::Usb if state.usb => 0x68d48a,
                Lamp::System if state.system => 0xff6159,
                Lamp::Charge if state.charging == 1 => 0xff6159,
                Lamp::Charge if state.charging == 2 => 0x68d48a,
                _ => 0x535b64,
            };
            fill(output, bounds, color);
        }
        for &(bounds, key) in &self.buttons {
            let color = match key {
                "Sym" => {
                    if state.sym {
                        0x78ccff
                    } else {
                        0x47627a
                    }
                }
                "Shift" => {
                    if state.shift {
                        0xf899dc
                    } else {
                        0x6a4f6a
                    }
                }
                "Fn" => {
                    if state.function {
                        0xffc166
                    } else {
                        0x6d6044
                    }
                }
                _ => continue,
            };
            let dot = Rect {
                x: bounds.x + bounds.w - 5,
                y: bounds.y + 2,
                w: 3,
                h: 3,
            };
            fill(output, dot, color);
        }
    }

    pub fn click(&self, x: usize, y: usize) -> Option<String> {
        let (sx, sy) = self.origin;
        if (sx..sx + WIDTH).contains(&x) && (sy + 154..sy + HEIGHT).contains(&y) {
            let centers = pupin_gfx::ui::KEY_CENTERS;
            return centers
                .iter()
                .position(|c| (x - sx).abs_diff(*c as usize) <= 28)
                .map(|slot| ((b'4' + slot as u8) as char).to_string());
        }
        let key = if let Some(scale) = self.photo_scale {
            let x = x * scale;
            let y = y * scale;
            if (340..440).contains(&y) {
                if (40..170).contains(&x) {
                    return Some("esc".into());
                }
                if (1160..1290).contains(&x) {
                    return Some("tab".into());
                }
            }
            let row = [498usize, 595, 693, 791]
                .iter()
                .position(|&cy| (cy - 61..=cy + 24).contains(&y))?;
            let col = [
                100usize, 213, 326, 437, 548, 661, 773, 886, 1000, 1111, 1223,
            ]
            .iter()
            .position(|&cx| x.abs_diff(cx) < 54)?;
            if row == 2 && col == 0 {
                return Some("Shift".into());
            }
            ROWS[row][col]
        } else {
            return self
                .buttons
                .iter()
                .find(|(rect, _)| rect.contains(x, y))
                .map(|(_, name)| (*name).into());
        };
        (!key.is_empty()).then(|| key.into())
    }
}

pub fn rgb565(value: u16) -> u32 {
    let (r, g, b) = (
        u32::from(value >> 11),
        u32::from(value >> 5) & 63,
        u32::from(value) & 31,
    );
    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_layouts_have_navigation_and_separate_hardware_indicator_preview() {
        for style in [Style::Rail, Style::Split, Style::Wide] {
            let layout = Layout::open(None, true, style).unwrap();
            for &(label, key) in &CONTROLS {
                let (button, _) = layout
                    .buttons
                    .iter()
                    .find(|(_, name)| *name == key)
                    .unwrap_or_else(|| panic!("missing {label}"));
                assert_eq!(
                    layout
                        .click(button.x + button.w / 2, button.y + 3)
                        .as_deref(),
                    Some(key)
                );
            }
            for key in ["Sym", "Shift", "Fn"] {
                let (button, _) = layout
                    .buttons
                    .iter()
                    .find(|(_, name)| *name == key)
                    .unwrap();
                let click = layout.click(button.x + button.w / 2, button.y + 3).unwrap();
                let mut modifiers = crate::keyboard::Modifiers::default();
                assert!(modifiers.apply(&click).is_none());
                assert_eq!(modifiers.layer(), Some(key));
            }
            let mut pixels = layout.background();
            let state = Indicators {
                usb: true,
                system: true,
                charging: 1,
                sym: true,
                ..Indicators::default()
            };
            layout.paint_indicators(&mut pixels, &state);
            assert!(pixels.contains(&0x68d48a));
            assert!(pixels.contains(&0xff6159));
            assert!(pixels.contains(&0x78ccff));
            layout.paint_indicators(&mut pixels, &Indicators::default());
            assert!(!pixels.contains(&0x78ccff));
        }
    }
}

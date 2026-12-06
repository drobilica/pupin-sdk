use crate::keyboard::ROWS;
use megalink_proto::{HEIGHT, WIDTH};
use std::fs::File;
use std::io;
use std::path::Path;

pub struct Layout {
    width: usize,
    height: usize,
    origin: (usize, usize),
    photo_scale: Option<usize>,
    background: Vec<u32>,
}

impl Layout {
    pub fn open(photo: Option<&Path>) -> io::Result<Self> {
        if let Some(photo) = photo {
            return Self::load_photo(photo);
        }
        let height = HEIGHT + ROWS.len() * 19 + 6;
        let mut background = vec![0x191c24; WIDTH * height];
        let mut keys = pupin_gfx::Canvas::new();
        keys.px.fill(0x18e4);
        let font = &pupin_gfx::font::fonts().s;
        for (row, labels) in ROWS.iter().enumerate() {
            for (col, &label) in labels
                .iter()
                .enumerate()
                .filter(|(_, label)| !label.is_empty())
            {
                let x = (col * WIDTH / 11 + 1) as i32;
                let y = (row * 19 + 3) as i32;
                keys.fill(x, y, 27, 17, pupin_gfx::Rgb(45, 55, 71));
                let text = match label {
                    "enter" => "Ent",
                    "back" => "Bk",
                    "space" => "Spc",
                    label => label,
                };
                font.draw(&mut keys, x + 3, y + 2, text, pupin_gfx::Rgb(235, 240, 248));
            }
        }
        for (pixel, color) in background[WIDTH * HEIGHT..].iter_mut().zip(keys.px.iter()) {
            *pixel = rgb565(*color);
        }
        Ok(Self {
            width: WIDTH,
            height,
            origin: (0, 0),
            photo_scale: None,
            background,
        })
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
            let row = y.checked_sub(HEIGHT + 3)? / 19;
            let col = x * 11 / WIDTH;
            *ROWS.get(row)?.get(col)?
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

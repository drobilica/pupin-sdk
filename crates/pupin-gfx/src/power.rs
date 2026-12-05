//! The backlight, from sysfs. The battery belongs to the power engine (`pupin-engine`).

use crate::sysfs;
use std::fs;
use std::path::PathBuf;

pub struct Backlight {
    dir: PathBuf,
    max: u32,
    original: Option<String>,
    applied: Option<u8>,
}

impl Backlight {
    pub fn open() -> Option<Backlight> {
        Backlight::at(sysfs::class("backlight").into_iter().next()?)
    }

    /// The backlight whose sysfs folder is `dir`.
    pub fn at(dir: PathBuf) -> Option<Backlight> {
        let max = sysfs::read(dir.join("max_brightness"))?;
        let original = sysfs::text(dir.join("brightness"));
        Some(Backlight { dir, max, original, applied: None })
    }

    /// Percent of full; 0 turns the backlight off. Writes only on a change.
    pub fn set(&mut self, pct: u8) -> std::io::Result<()> {
        if self.applied == Some(pct) {
            return Ok(());
        }
        let level = if pct == 0 { 0 } else { (u32::from(pct.min(100)) * self.max / 100).max(1) };
        fs::write(self.dir.join("brightness"), level.to_string())?;
        self.applied = Some(pct);
        Ok(())
    }

    /// Another program may have changed it: the next `set` writes again.
    pub fn forget(&mut self) {
        self.applied = None;
    }

    /// The level found at `open`, unless that was 0.
    pub fn restore(&self) {
        if let Some(v) = self.original.as_ref().filter(|v| v.parse::<u32>().is_ok_and(|v| v > 0)) {
            let _ = fs::write(self.dir.join("brightness"), v);
        }
    }
}

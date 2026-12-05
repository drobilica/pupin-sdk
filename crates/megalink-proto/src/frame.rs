use crate::wire::{FrameUpdate, ProtoError, RowRun};

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 170;
pub const ROW_BYTES: usize = WIDTH * 2;
pub const FRAME_BYTES: usize = ROW_BYTES * HEIGHT;

fn rows(runs: &[RowRun]) -> impl Iterator<Item = usize> + '_ {
    runs.iter().flat_map(|r| r.y as usize..(r.y + r.n) as usize)
}

fn changed_runs(prev: &[u8], cur: &[u8]) -> Vec<RowRun> {
    let mut runs: Vec<RowRun> = Vec::new();
    for y in 0..HEIGHT {
        let r = y * ROW_BYTES..(y + 1) * ROW_BYTES;
        if prev[r.clone()] != cur[r] {
            match runs.last_mut() {
                Some(last) if (last.y + last.n) as usize == y => last.n += 1,
                _ => runs.push(RowRun { y: y as u32, n: 1 }),
            }
        }
    }
    runs
}

pub struct Encoder {
    prev: Vec<u8>,
    seq: u64,
    keyframe: bool,
}

impl Default for Encoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder {
    pub fn new() -> Self {
        Encoder { prev: vec![0; FRAME_BYTES], seq: 0, keyframe: true }
    }

    pub fn reset(&mut self) {
        self.keyframe = true;
    }

    pub fn update(&mut self, cur: &[u8]) -> Option<FrameUpdate> {
        assert_eq!(cur.len(), FRAME_BYTES, "frame must be {WIDTH}x{HEIGHT} RGB565");
        let keyframe = self.keyframe;
        if keyframe {
            self.prev.fill(0);
        }
        let runs = if keyframe {
            vec![RowRun { y: 0, n: HEIGHT as u32 }]
        } else {
            changed_runs(&self.prev, cur)
        };
        if runs.is_empty() {
            return None;
        }
        let mut xored = Vec::with_capacity(runs.iter().map(|r| r.n as usize).sum::<usize>() * ROW_BYTES);
        for y in rows(&runs) {
            let r = y * ROW_BYTES..(y + 1) * ROW_BYTES;
            xored.extend(cur[r.clone()].iter().zip(&self.prev[r]).map(|(a, b)| a ^ b));
        }
        self.prev.copy_from_slice(cur);
        self.keyframe = false;
        self.seq += 1;
        Some(FrameUpdate { seq: self.seq, keyframe, runs, data: lz4_flex::block::compress(&xored) })
    }
}

pub struct Decoder {
    fb: Vec<u8>,
    synced: bool,
    seq: u64,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Decoder { fb: vec![0; FRAME_BYTES], synced: false, seq: 0 }
    }

    pub fn frame(&self) -> &[u8] {
        &self.fb
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn synced(&self) -> bool {
        self.synced
    }

    pub fn apply(&mut self, u: &FrameUpdate) -> Result<(), ProtoError> {
        if !u.keyframe && !self.synced {
            return Err(ProtoError::Frame("delta before the first keyframe"));
        }
        if !u.keyframe && u.seq != self.seq.wrapping_add(1) {
            return Err(ProtoError::Frame("delta out of sequence"));
        }
        let mut next = 0u32;
        let mut total = 0usize;
        for r in &u.runs {
            let end = r.y.checked_add(r.n).filter(|&e| r.n > 0 && r.y >= next && e as usize <= HEIGHT);
            let Some(end) = end else {
                return Err(ProtoError::Frame("row runs out of order or out of range"));
            };
            next = end;
            total += r.n as usize;
        }
        let mut xored = vec![0u8; total * ROW_BYTES];
        let n = lz4_flex::block::decompress_into(&u.data, &mut xored)
            .map_err(|_| ProtoError::Frame("corrupt row data"))?;
        if n != xored.len() {
            return Err(ProtoError::Frame("row data has the wrong size"));
        }
        if u.keyframe {
            self.fb.fill(0);
        }
        for (i, y) in rows(&u.runs).enumerate() {
            let src = &xored[i * ROW_BYTES..(i + 1) * ROW_BYTES];
            for (d, s) in self.fb[y * ROW_BYTES..(y + 1) * ROW_BYTES].iter_mut().zip(src) {
                *d ^= s;
            }
        }
        self.synced = true;
        self.seq = u.seq;
        Ok(())
    }
}

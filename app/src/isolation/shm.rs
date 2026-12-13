//! Shared-memory Program frames between the studio and the on-air process (CWXB-219).
//!
//! One memory-mapped file holds a small header and two picture slots (double buffer). The writer
//! fills the slot not being read, then publishes it by bumping the sequence number; the reader
//! copies the newest slot and checks the sequence didn't move while it copied (a seqlock), so it
//! never gets a half-written picture. A 1080p frame is about 8 MB; nothing is ever sent through
//! a socket.

use std::{
    fs::OpenOptions,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{anyhow, Context as _, Result};
use memmap2::MmapMut;

const MAGIC: u64 = 0x4357_5846_5241_4D31; // "CWXFRAM1"
const HEADER: usize = 64;
/// Largest picture a slot holds (4K RGBA).
pub const MAX_W: u32 = 3840;
pub const MAX_H: u32 = 2160;
const SLOT: usize = (MAX_W as usize) * (MAX_H as usize) * 4;

/// Header layout (u64 words): magic, seq, width, height, slot. `seq` is odd while a write is in
/// progress (readers wait), even once published.
struct Header<'a>(&'a [AtomicU64]);

impl Header<'_> {
    fn magic(&self) -> &AtomicU64 {
        &self.0[0]
    }
    fn seq(&self) -> &AtomicU64 {
        &self.0[1]
    }
    fn width(&self) -> &AtomicU64 {
        &self.0[2]
    }
    fn height(&self) -> &AtomicU64 {
        &self.0[3]
    }
    fn slot(&self) -> &AtomicU64 {
        &self.0[4]
    }
}

pub struct FrameRing {
    map: MmapMut,
}

// The map is only used through atomics and the seqlock protocol.
unsafe impl Send for FrameRing {}

impl FrameRing {
    /// Opens (creating and sizing if needed) the frame file at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).with_context(|| format!("open {}", path.display()))?;
        let size = (HEADER + 2 * SLOT) as u64;
        if file.metadata()?.len() != size {
            file.set_len(size)?;
        }
        let map = unsafe { MmapMut::map_mut(&file)? };
        let ring = Self { map };
        let h = ring.header();
        if h.magic().load(Ordering::Acquire) != MAGIC {
            h.seq().store(0, Ordering::Release);
            h.magic().store(MAGIC, Ordering::Release);
        }
        Ok(ring)
    }

    fn header(&self) -> Header<'_> {
        // SAFETY: the map is at least HEADER bytes, page-aligned, and only touched atomically.
        let words = unsafe { std::slice::from_raw_parts(self.map.as_ptr() as *const AtomicU64, HEADER / 8) };
        Header(words)
    }

    /// Latest published sequence number (0 = nothing yet).
    pub fn seq(&self) -> u64 {
        self.header().seq().load(Ordering::Acquire) / 2
    }

    /// Publishes one RGBA picture.
    pub fn write(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
        if width > MAX_W || height > MAX_H || rgba.len() != (width * height * 4) as usize {
            return Err(anyhow!("frame {width}x{height} doesn't fit the shared buffer"));
        }
        let (seq, slot) = {
            let h = self.header();
            (h.seq().load(Ordering::Acquire), h.slot().load(Ordering::Acquire))
        };
        let next_slot = (slot + 1) % 2;
        let start = HEADER + next_slot as usize * SLOT;
        // Marked "writing" before any byte changes, so a reader that copied this slot two writes
        // ago sees the sequence move and copies again.
        self.header().seq().store(seq | 1, Ordering::Release);
        self.map[start..start + rgba.len()].copy_from_slice(rgba);
        let h = self.header();
        h.width().store(width as u64, Ordering::Release);
        h.height().store(height as u64, Ordering::Release);
        h.slot().store(next_slot, Ordering::Release);
        h.seq().store((seq | 1) + 1, Ordering::Release);
        Ok(())
    }

    /// The newest picture if it's newer than `after` (a sequence from an earlier read).
    pub fn read_newer(&self, after: u64) -> Option<(u64, u32, u32, Vec<u8>)> {
        for _ in 0..8 {
            let h = self.header();
            let s1 = h.seq().load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::thread::yield_now();
                continue;
            }
            if s1 / 2 <= after {
                return None;
            }
            let (w, hgt, slot) = (h.width().load(Ordering::Acquire) as u32, h.height().load(Ordering::Acquire) as u32, h.slot().load(Ordering::Acquire) as usize);
            let len = (w as usize) * (hgt as usize) * 4;
            if len == 0 || len > SLOT {
                return None;
            }
            let start = HEADER + slot * SLOT;
            let data = self.map[start..start + len].to_vec();
            // A writer only ever fills the other slot, but two quick writes could land on this
            // one: check nothing moved past the slot we copied.
            let s2 = self.header().seq().load(Ordering::Acquire);
            if s2 == s1 || (s2 == s1 + 2 && self.header().slot().load(Ordering::Acquire) as usize != slot) {
                return Some((s1 / 2, w, hgt, data));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_and_reader_share_frames() {
        let dir = std::env::temp_dir().join(format!("cwx-shm-test-{}", std::process::id()));
        let path = dir.join("frames.bin");
        let mut w = FrameRing::open(&path).unwrap();
        let r = FrameRing::open(&path).unwrap();
        assert!(r.read_newer(0).is_none(), "nothing yet");
        let pic: Vec<u8> = (0..64 * 36 * 4).map(|i| (i % 251) as u8).collect();
        w.write(64, 36, &pic).unwrap();
        let (seq, width, height, data) = r.read_newer(0).unwrap();
        assert_eq!((width, height), (64, 36));
        assert_eq!(data, pic);
        assert!(r.read_newer(seq).is_none(), "nothing newer");
        let pic2 = vec![7u8; 32 * 18 * 4];
        w.write(32, 18, &pic2).unwrap();
        let (seq2, _, _, data2) = r.read_newer(seq).unwrap();
        assert!(seq2 > seq);
        assert_eq!(data2, pic2);
        assert!(w.write(9999, 9999, &[]).is_err());
        drop((w, r));
        let _ = std::fs::remove_dir_all(dir);
    }
}

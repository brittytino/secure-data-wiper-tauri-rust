//! Whole-drive overwrite with a full read-back after the final pass.

use crate::{cancelled, platform, Drive, Meter, Method, Outcome, Pattern, Sink};
use anyhow::{bail, Context, Result};
use rand_chacha::rand_core::{RngCore, SeedableRng};
use rand_chacha::ChaCha20Rng;
use std::io;
use std::sync::atomic::AtomicBool;

pub const CHUNK: usize = 4 * 1024 * 1024;
const BLOCK: usize = 4096;
/// A drive refusing more than this is failing, not merely worn.
const MAX_BAD: u64 = 64 * 1024 * 1024;

/// Page-aligned memory: unbuffered device I/O requires it.
pub struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}
impl AlignedBuf {
    pub fn new(len: usize) -> Self {
        assert!(len > 0);
        let layout = std::alloc::Layout::from_size_align(len, BLOCK).unwrap();
        // SAFETY: the size is not zero, and a null result is handled.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        AlignedBuf { ptr, len }
    }
}
impl Drop for AlignedBuf {
    fn drop(&mut self) {
        let layout = std::alloc::Layout::from_size_align(self.len, BLOCK).unwrap();
        // SAFETY: allocated in `new` with this same layout.
        unsafe { std::alloc::dealloc(self.ptr, layout) }
    }
}
impl std::ops::Deref for AlignedBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: ptr is valid for len initialised bytes for the life of self.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}
impl std::ops::DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and &mut self makes it exclusive.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

/// Produces a pass's bytes in order, and the same bytes again for checking.
pub struct Source {
    pattern: Pattern,
    rng: ChaCha20Rng,
}
impl Source {
    pub fn new(pattern: Pattern, seed: [u8; 32]) -> Self {
        Source { pattern, rng: ChaCha20Rng::from_seed(seed) }
    }
    pub fn fill(&mut self, buf: &mut [u8]) {
        match self.pattern {
            Pattern::Byte(b) => buf.fill(b),
            Pattern::Random => self.rng.fill_bytes(buf),
        }
    }
}

pub fn seed() -> Result<[u8; 32]> {
    let mut s = [0u8; 32];
    getrandom::fill(&mut s).map_err(|e| anyhow::anyhow!("no system randomness: {e}"))?;
    Ok(s)
}

/// A device opened for unbuffered, exclusive access.
pub trait Device {
    fn size(&self) -> u64;
    fn write_at(&mut self, off: u64, buf: &[u8]) -> io::Result<()>;
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
}

/// Decides whether the drive now at `wanted.path` may be erased. Names like
/// /dev/sdb are reused when things are unplugged, so a path is never enough.
pub fn permit(present: Vec<Drive>, wanted: &Drive) -> Result<Drive> {
    let now = present
        .into_iter()
        .find(|d| d.path == wanted.path)
        .with_context(|| format!("{} is no longer connected.", wanted.path))?;
    if let Some(why) = &now.blocked {
        bail!("{why} Nothing was erased.");
    }
    if (&now.model, &now.serial, now.size_bytes) != (&wanted.model, &wanted.serial, wanted.size_bytes) {
        bail!("{} is now a different drive from the one you picked. Nothing was erased.", wanted.path);
    }
    Ok(now)
}

pub fn erase_drive(wanted: &Drive, method: Method, sink: Sink, cancel: &AtomicBool) -> Result<Outcome> {
    let drive = permit(platform::list_drives()?, wanted)?;
    let mut dev = platform::open_drive(&drive)?;
    let out = erase_device(dev.as_mut(), method, sink, cancel)?;
    drop(dev);
    platform::rescan(&drive);
    Ok(out)
}

/// True for errors that concern one spot on the medium, not the whole device.
fn is_media_error(e: &io::Error) -> bool {
    match e.raw_os_error() {
        #[cfg(unix)]
        Some(c) => c == libc::EIO,
        // CRC, sector not found, write fault, read fault, I/O device error
        #[cfg(windows)]
        Some(c) => matches!(c, 23 | 27 | 29 | 30 | 1117),
        _ => false,
    }
}

pub fn erase_device(dev: &mut dyn Device, method: Method, sink: Sink, cancel: &AtomicBool) -> Result<Outcome> {
    let size = dev.size();
    if size == 0 {
        bail!("The drive reports a size of zero. If it is a card reader, check that a card is inserted.");
    }
    let passes = method.passes();
    let n = passes.len() as u32;
    let mut meter = Meter::new(sink, size.saturating_mul(n as u64 + 1), n);
    let mut out = Outcome { items: 1, ..Default::default() };
    let mut buf = AlignedBuf::new(CHUNK);
    let mut one = AlignedBuf::new(BLOCK);
    let mut last_seed = [0u8; 32];

    for (i, pattern) in passes.iter().enumerate() {
        last_seed = seed()?;
        let mut src = Source::new(*pattern, last_seed);
        meter.phase("write", i as u32 + 1, size);
        let (mut bad, mut off) = (0u64, 0u64);
        while off < size {
            if cancelled(cancel) {
                out.cancelled = true;
                let _ = dev.flush();
                return Ok(out);
            }
            let len = (size - off).min(CHUNK as u64) as usize;
            src.fill(&mut buf[..len]);
            match dev.write_at(off, &buf[..len]) {
                Ok(()) => {}
                Err(e) if is_media_error(&e) => {
                    // Step through in small blocks, to lose only the bad ones
                    for p in (0..len).step_by(BLOCK) {
                        let l = BLOCK.min(len - p);
                        one[..l].copy_from_slice(&buf[p..p + l]);
                        match dev.write_at(off + p as u64, &one[..l]) {
                            Ok(()) => {}
                            Err(e) if is_media_error(&e) => bad += l as u64,
                            Err(e) => return Err(e).with_context(|| format!("Writing stopped at byte {off}")),
                        }
                    }
                    if bad > MAX_BAD {
                        bail!("The drive is failing: it refused more than 64 MB of writes. Destroy it physically instead.");
                    }
                }
                Err(e) => return Err(e).with_context(|| format!("Writing stopped at byte {off}")),
            }
            off += len as u64;
            meter.advance(len as u64);
        }
        dev.flush().context("The drive did not confirm that its cache was written")?;
        out.bytes_written += size - bad;
        out.unwritable_bytes = out.unwritable_bytes.max(bad);
    }

    let mut src = Source::new(passes[passes.len() - 1], last_seed);
    let mut want = AlignedBuf::new(CHUNK);
    meter.phase("verify", n, size);
    let mut off = 0u64;
    while off < size {
        if cancelled(cancel) {
            out.cancelled = true;
            return Ok(out);
        }
        let len = (size - off).min(CHUNK as u64) as usize;
        src.fill(&mut want[..len]);
        match dev.read_at(off, &mut buf[..len]) {
            Ok(()) => out.mismatched_bytes += differing(&buf[..len], &want[..len]),
            Err(e) if is_media_error(&e) => {
                for p in (0..len).step_by(BLOCK) {
                    let l = BLOCK.min(len - p);
                    match dev.read_at(off + p as u64, &mut one[..l]) {
                        Ok(()) => out.mismatched_bytes += differing(&one[..l], &want[p..p + l]),
                        Err(e) if is_media_error(&e) => out.mismatched_bytes += l as u64,
                        Err(e) => return Err(e).with_context(|| format!("Reading back stopped at byte {off}")),
                    }
                }
            }
            Err(e) => return Err(e).with_context(|| format!("Reading back stopped at byte {off}")),
        }
        out.bytes_verified += len as u64;
        off += len as u64;
        meter.advance(len as u64);
    }
    meter.emit();
    Ok(out)
}

pub fn differing(a: &[u8], b: &[u8]) -> u64 {
    if a == b {
        return 0;
    }
    a.iter().zip(b).filter(|(x, y)| x != y).count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drive held in memory.
    struct Fake {
        data: Vec<u8>,
        /// Blocks that fail to write
        dead: Vec<u64>,
        /// Accepts writes to this byte but keeps the old value, like a fake USB stick
        lies: Option<usize>,
    }
    impl Device for Fake {
        fn size(&self) -> u64 {
            self.data.len() as u64
        }
        fn write_at(&mut self, off: u64, buf: &[u8]) -> io::Result<()> {
            let end = off + buf.len() as u64;
            if self.dead.iter().any(|b| b * 4096 < end && (b + 1) * 4096 > off) {
                return Err(io::Error::from_raw_os_error(if cfg!(windows) { 1117 } else { 5 }));
            }
            let keep = self.lies.map(|i| (i, self.data[i]));
            self.data[off as usize..end as usize].copy_from_slice(buf);
            if let Some((i, v)) = keep {
                self.data[i] = v;
            }
            Ok(())
        }
        fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
            buf.copy_from_slice(&self.data[off as usize..off as usize + buf.len()]);
            Ok(())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    fn fake(n: usize) -> Fake {
        Fake { data: vec![0xAB; n], dead: vec![], lies: None }
    }
    fn go(f: &mut Fake, m: Method) -> Outcome {
        erase_device(f, m, &mut |_| {}, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn zeros_reach_every_byte_including_an_odd_tail() {
        let mut f = fake(CHUNK * 2 + 512);
        let o = go(&mut f, Method::Zero);
        assert!(o.clean());
        assert!(f.data.iter().all(|b| *b == 0));
        assert_eq!(o.bytes_verified, f.data.len() as u64);
    }
    #[test]
    fn three_passes_write_three_times() {
        let mut f = fake(CHUNK + 4096);
        let o = go(&mut f, Method::Three);
        assert!(o.clean());
        assert_eq!(o.bytes_written, 3 * f.data.len() as u64);
        assert!(f.data.iter().filter(|b| **b == 0xAB).count() < f.data.len() / 100);
    }
    #[test]
    fn a_refused_block_is_counted_and_not_clean() {
        let mut f = fake(CHUNK);
        f.dead = vec![3];
        let o = go(&mut f, Method::Zero);
        assert_eq!((o.unwritable_bytes, o.mismatched_bytes), (4096, 4096));
        assert!(!o.clean());
        assert!(f.data[4 * 4096..].iter().all(|b| *b == 0));
    }
    #[test]
    fn a_drive_that_lies_is_caught() {
        let mut f = fake(CHUNK);
        f.lies = Some(777);
        let o = go(&mut f, Method::Zero);
        assert_eq!(o.mismatched_bytes, 1);
        assert!(!o.clean());
    }
    #[test]
    fn cancelling_is_never_clean() {
        let o = erase_device(&mut fake(CHUNK), Method::Zero, &mut |_| {}, &AtomicBool::new(true)).unwrap();
        assert!(o.cancelled && !o.clean());
    }

    // The decision is a pure function, so it is tested on made-up drives and
    // no test ever asks the eraser for something it is meant to refuse.
    #[test]
    fn only_the_same_unblocked_drive_is_permitted() {
        let d = Drive { path: "x1".into(), model: "M".into(), serial: "S".into(), size_bytes: 10, ..Default::default() };
        assert!(permit(vec![d.clone()], &d).is_ok());
        assert!(permit(vec![], &d).is_err());
        for changed in [
            Drive { model: "N".into(), ..d.clone() },
            Drive { serial: "T".into(), ..d.clone() },
            Drive { size_bytes: 11, ..d.clone() },
            Drive { blocked: Some("In use.".into()), ..d.clone() },
        ] {
            assert!(permit(vec![changed], &d).is_err());
        }
    }
}

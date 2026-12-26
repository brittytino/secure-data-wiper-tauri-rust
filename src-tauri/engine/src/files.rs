//! File, folder and free-space erasing. No administrator rights needed.

use crate::raw::{differing, seed, Source};
use crate::{cancelled, Meter, Method, Outcome, Pattern, Sink};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const CHUNK: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Survey {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// Paths that will not be touched, with the reason
    pub refused: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Volume {
    pub mount: String,
    pub name: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
}

pub fn list_volumes() -> Vec<Volume> {
    let mut v: Vec<Volume> = sysinfo::Disks::new_with_refreshed_list()
        .iter()
        .filter(|d| d.total_space() > 0 && !d.is_read_only())
        .map(|d| Volume {
            mount: d.mount_point().to_string_lossy().into(),
            name: d.name().to_string_lossy().into(),
            file_system: d.file_system().to_string_lossy().into(),
            total: d.total_space(),
            free: d.available_space(),
        })
        // The sealed system half of a Mac start-up disk shares its space with Data
        .filter(|v| !(cfg!(target_os = "macos") && v.mount == "/"))
        .filter(|v| cfg!(windows) || !["/boot", "/snap", "/efi"].iter().any(|p| Path::new(&v.mount).starts_with(p)))
        .collect();
    v.sort_by(|a, b| a.mount.cmp(&b.mount));
    v.dedup_by(|a, b| a.mount == b.mount);
    v
}

/// Folders that must survive whatever is picked.
struct Protected {
    homes: Vec<PathBuf>,
    system: Vec<PathBuf>,
}

impl Protected {
    fn here() -> Self {
        let system: &[&str] = if cfg!(windows) {
            &["C:\\Windows", "C:\\Program Files", "C:\\Program Files (x86)", "C:\\ProgramData"]
        } else if cfg!(target_os = "macos") {
            &["/System", "/Library", "/usr", "/bin", "/sbin", "/private/etc", "/Applications"]
        } else {
            &["/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/boot", "/dev", "/proc", "/sys", "/var/lib"]
        };
        let real = |p: &Path| fs::canonicalize(p).ok();
        Protected {
            homes: ["HOME", "USERPROFILE"].iter().filter_map(std::env::var_os)
                .filter(|h| !h.is_empty()).filter_map(|h| real(Path::new(&h))).collect(),
            system: system.iter().filter_map(|s| real(Path::new(s))).collect(),
        }
    }
    /// Why `real`, an already resolved path, must not be erased.
    fn objection(&self, real: &Path) -> Option<&'static str> {
        if real.parent().is_none() {
            Some("this is a whole volume. Erase the drive instead")
        } else if self.homes.iter().any(|h| h.starts_with(real)) {
            Some("contains your entire home folder")
        } else if self.system.iter().any(|s| s.starts_with(real) || real.starts_with(s)) {
            Some("belongs to the operating system")
        } else {
            None
        }
    }
}

fn refusal(path: &Path, protected: &Protected) -> Option<String> {
    let resolve = || -> Result<PathBuf> {
        if fs::symlink_metadata(path)?.file_type().is_symlink() {
            // A link is judged by where it lives, since only the link is removed
            let parent = path.parent().context("cannot be resolved")?;
            Ok(fs::canonicalize(parent)?.join(path.file_name().context("cannot be resolved")?))
        } else {
            Ok(fs::canonicalize(path)?)
        }
    };
    let why = match resolve() {
        Ok(real) => protected.objection(&real)?.to_string(),
        Err(e) => e.to_string(),
    };
    Some(format!("{}: {why}", path.display()))
}

/// Everything under `p`, without following links. Folders come after their contents.
fn walk(p: &Path, files: &mut Vec<(PathBuf, u64)>, rest: &mut Vec<PathBuf>, problems: &mut Vec<String>) {
    let mut fail = |e: std::io::Error| problems.push(format!("{}: {e}", p.display()));
    let meta = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) => return fail(e),
    };
    if meta.is_dir() {
        let entries = match fs::read_dir(p).and_then(|d| d.collect::<Result<Vec<_>, _>>()) {
            Ok(v) => v,
            Err(e) => return fail(e),
        };
        entries.iter().for_each(|e| walk(&e.path(), files, rest, problems));
        rest.push(p.into());
    } else if meta.is_file() {
        files.push((p.into(), meta.len()));
    } else {
        // Links, sockets and pipes hold no data of their own
        rest.push(p.into());
    }
}

pub fn survey(paths: &[String]) -> Survey {
    let protected = Protected::here();
    let mut s = Survey::default();
    let (mut files, mut rest) = (vec![], vec![]);
    for p in paths.iter().map(Path::new) {
        match refusal(p, &protected) {
            Some(r) => s.refused.push(r),
            None => walk(p, &mut files, &mut rest, &mut s.refused),
        }
    }
    s.files = files.len() as u64;
    s.folders = rest.iter().filter(|p| p.is_dir() && !p.is_symlink()).count() as u64;
    s.bytes = files.iter().map(|f| f.1).sum();
    s
}

/// Asks the OS to forget cached pages, so reading back goes to the disk.
fn drop_cache(f: &File) {
    #[cfg(target_os = "linux")]
    // SAFETY: a plain syscall on an open descriptor.
    unsafe {
        libc::posix_fadvise(std::os::fd::AsRawFd::as_raw_fd(f), 0, 0, libc::POSIX_FADV_DONTNEED);
    }
    #[cfg(target_os = "macos")]
    // SAFETY: a plain syscall on an open descriptor.
    unsafe {
        libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(f), libc::F_NOCACHE, 1);
    }
    #[cfg(windows)]
    let _ = f;
}

fn random_name() -> Result<String> {
    Ok(seed()?[..8].iter().map(|b| format!("{b:02x}")).collect())
}

/// Renames to a meaningless name first, so the old one is not left behind in
/// the folder's own record.
fn unlink(p: &Path, dir: bool) -> Result<()> {
    let target = p.with_file_name(random_name()?);
    let last = if !target.exists() && fs::rename(p, &target).is_ok() { target } else { p.to_path_buf() };
    if dir {
        fs::remove_dir(&last)?
    } else if let Err(e) = fs::remove_file(&last) {
        // Windows removes a link to a folder as if it were a folder
        if !(cfg!(windows) && last.is_symlink() && fs::remove_dir(&last).is_ok()) {
            return Err(e.into());
        }
    }
    Ok(())
}

/// Returns false if cancelled part-way.
fn overwrite(f: &mut File, len: u64, method: Method, m: &mut Meter, cancel: &AtomicBool, out: &mut Outcome) -> Result<bool> {
    let mut buf = vec![0u8; CHUNK];
    let mut want = vec![0u8; CHUNK];
    let passes = method.passes();
    let mut last = [0u8; 32];
    for pattern in passes {
        last = seed()?;
        let mut src = Source::new(*pattern, last);
        f.seek(SeekFrom::Start(0))?;
        let mut left = len;
        while left > 0 {
            if cancelled(cancel) {
                return Ok(false);
            }
            let n = left.min(CHUNK as u64) as usize;
            src.fill(&mut buf[..n]);
            f.write_all(&buf[..n])?;
            left -= n as u64;
            out.bytes_written += n as u64;
            m.advance(n as u64);
        }
        f.sync_all()?;
    }
    drop_cache(f);
    f.seek(SeekFrom::Start(0))?;
    let mut src = Source::new(passes[passes.len() - 1], last);
    let (mut left, mut bad) = (len, 0);
    while left > 0 {
        if cancelled(cancel) {
            return Ok(false);
        }
        let n = left.min(CHUNK as u64) as usize;
        src.fill(&mut want[..n]);
        f.read_exact(&mut buf[..n])?;
        bad += differing(&buf[..n], &want[..n]);
        left -= n as u64;
        out.bytes_verified += n as u64;
        m.advance(n as u64);
    }
    if bad > 0 {
        out.mismatched_bytes += bad;
        bail!("{bad} bytes did not read back as written, so it was left in place");
    }
    Ok(true)
}

fn erase_one(p: &Path, len: u64, method: Method, m: &mut Meter, cancel: &AtomicBool, out: &mut Outcome) -> Result<bool> {
    let mut f = OpenOptions::new().read(true).write(true).open(p)?;
    if !overwrite(&mut f, len, method, m, cancel, out)? {
        return Ok(false);
    }
    f.set_len(0)?;
    f.sync_all()?;
    drop(f);
    unlink(p, false)?;
    Ok(true)
}

pub fn erase_files(paths: &[String], method: Method, sink: Sink, cancel: &AtomicBool) -> Result<Outcome> {
    let protected = Protected::here();
    let refused: Vec<String> = paths.iter().filter_map(|p| refusal(Path::new(p), &protected)).collect();
    if !refused.is_empty() {
        bail!("Nothing was erased. {}", refused.join("; "));
    }
    let mut out = Outcome::default();
    let (mut files, mut rest) = (vec![], vec![]);
    for p in paths {
        walk(Path::new(p), &mut files, &mut rest, &mut out.problems);
    }
    // The same file can be picked twice, directly and through its folder
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.0.clone()));
    rest.retain(|f| seen.insert(f.clone()));

    let n = method.passes().len() as u64;
    let bytes = files.iter().map(|f| f.1).sum::<u64>() * (n + 1);
    let mut meter = Meter::new(sink, bytes, n as u32);
    meter.phase("write", 1, bytes);
    for (p, len) in &files {
        meter.state.detail = p.file_name().unwrap_or_default().to_string_lossy().into();
        match erase_one(p, *len, method, &mut meter, cancel, &mut out) {
            Ok(true) => out.items += 1,
            Ok(false) => {
                out.cancelled = true;
                return Ok(out);
            }
            Err(e) => out.problems.push(format!("{}: {e}", p.display())),
        }
    }
    for p in rest {
        let dir = p.is_dir() && !p.is_symlink();
        // A folder still holding a file that failed has already been reported
        if dir && fs::read_dir(&p).is_ok_and(|mut d| d.next().is_some()) {
            continue;
        }
        if let Err(e) = unlink(&p, dir) {
            out.problems.push(format!("{}: {e}", p.display()));
        }
    }
    meter.emit();
    Ok(out)
}

/// Removes the fill files however the job ends.
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Left alone, so other programs can keep saving while the disk fills up.
pub const RESERVE: u64 = 128 * 1024 * 1024;

/// Fills the volume's unused space with random data, then releases it.
/// `limit` caps the amount written; the app passes no limit.
pub fn fill_free_space(mount: &str, limit: u64, sink: Sink, cancel: &AtomicBool) -> Result<Outcome> {
    let volume = list_volumes().into_iter().find(|v| v.mount == mount)
        .with_context(|| format!("{mount} is no longer available."))?;
    let goal = volume.free.saturating_sub(RESERVE).min(limit);
    if goal == 0 {
        bail!("There is less than 128 MB free here, so there is nothing to fill.");
    }
    // The root of a start-up disk is often not writable. The home folder on the
    // same volume is just as good a place, since free space is shared.
    let homes = ["HOME", "USERPROFILE"].iter().filter_map(std::env::var_os).map(PathBuf::from)
        .filter(|h| volume_of(h).as_deref() == Some(mount));
    let name = format!(".lastwrite-{}", random_name()?);
    let dir = std::iter::once(PathBuf::from(mount)).chain(homes)
        .map(|r| r.join(&name))
        .find(|d| fs::create_dir(d).is_ok())
        .with_context(|| format!("You do not have permission to write to {mount}."))?;
    let _cleanup = Cleanup(dir.clone());

    let mut out = Outcome::default();
    let mut meter = Meter::new(sink, goal, 1);
    meter.phase("write", 1, goal);
    let mut src = Source::new(Pattern::Random, seed()?);
    let mut buf = vec![0u8; CHUNK];
    let mut left = goal;
    'fill: while left > 0 {
        let mut f = File::create(dir.join(random_name()?))?;
        // Well under the 4 GB limit of FAT32
        let mut room = 1u64 << 30;
        while room > 0 && left > 0 {
            if cancelled(cancel) {
                out.cancelled = true;
                return Ok(out);
            }
            let n = left.min(CHUNK as u64) as usize;
            src.fill(&mut buf[..n]);
            match f.write_all(&buf[..n]) {
                Ok(()) => {}
                // Something else used the space first: full is full
                Err(e) if e.kind() == ErrorKind::StorageFull => {
                    let _ = f.sync_all();
                    break 'fill;
                }
                Err(e) => return Err(e.into()),
            }
            room = room.saturating_sub(n as u64);
            left -= n as u64;
            out.bytes_written += n as u64;
            meter.advance(n as u64);
        }
        f.sync_all()?;
    }
    meter.emit();
    Ok(out)
}

/// The mount point holding a path: the longest one that is a prefix of it.
pub fn volume_of(p: &Path) -> Option<String> {
    let text = fs::canonicalize(p).ok()?.to_string_lossy().replace("\\\\?\\", "");
    let vols = list_volumes();
    let data = "/System/Volumes/Data";
    if cfg!(target_os = "macos") && !text.starts_with("/Volumes/") && vols.iter().any(|v| v.mount == data) {
        return Some(data.into());
    }
    vols.into_iter()
        .filter(|v| Path::new(&text).starts_with(&v.mount))
        .max_by_key(|v| v.mount.len())
        .map(|v| v.mount)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erases something inside a temporary folder the test made. Nothing else
    /// is ever passed to the eraser: refusals are tested on the pure check.
    fn erase(t: &tempfile::TempDir, name: &str, m: Method) -> Result<Outcome> {
        let p = t.path().join(name);
        erase_files(&[p.to_string_lossy().into()], m, &mut |_| {}, &AtomicBool::new(false))
    }

    #[test]
    fn a_folder_tree_is_overwritten_and_gone() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("tax");
        fs::create_dir_all(d.join("2019/scans")).unwrap();
        fs::write(d.join("2019/scans/a.pdf"), vec![7u8; CHUNK + 13]).unwrap();
        fs::write(d.join("empty"), b"").unwrap();
        let o = erase(&t, "tax", Method::Random).unwrap();
        assert!(o.clean(), "{o:?}");
        assert_eq!((o.items, o.bytes_verified), (2, CHUNK as u64 + 13));
        assert_eq!(fs::read_dir(t.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_old_contents_are_replaced_in_place() {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(b"account 12345678").unwrap();
        let mut sink = |_| {};
        let mut m = Meter::new(&mut sink, 32, 1);
        let mut o = Outcome::default();
        assert!(overwrite(&mut f, 16, Method::Zero, &mut m, &AtomicBool::new(false), &mut o).unwrap());
        let mut now = vec![];
        f.seek(SeekFrom::Start(0)).unwrap();
        f.read_to_end(&mut now).unwrap();
        assert_eq!(now, [0u8; 16]);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_removed_but_never_followed() {
        let t = tempfile::tempdir().unwrap();
        let keep = t.path().join("keep");
        fs::create_dir(&keep).unwrap();
        fs::write(keep.join("photo"), b"mine").unwrap();
        fs::create_dir(t.path().join("d")).unwrap();
        std::os::unix::fs::symlink(&keep, t.path().join("d/link")).unwrap();
        assert!(erase(&t, "d", Method::Zero).unwrap().clean());
        assert!(!t.path().join("d").exists());
        assert_eq!(fs::read(keep.join("photo")).unwrap(), b"mine");
    }

    #[test]
    fn protected_places_are_objected_to() {
        let t = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(t.path()).unwrap();
        let p = Protected { homes: vec![root.join("users/ana")], system: vec![root.join("sys")] };
        for bad in ["", "users", "users/ana", "sys", "sys/bin/tool"] {
            assert!(p.objection(&root.join(bad)).is_some(), "{bad}");
        }
        for fine in ["users/ana/tax", "users/bo", "system-notes"] {
            assert_eq!(p.objection(&root.join(fine)), None, "{fine}");
        }
        assert!(p.objection(root.ancestors().last().unwrap()).is_some());
        // This machine's own list is filled in
        let here = Protected::here();
        assert!(!here.homes.is_empty() && here.system.len() > 2, "{:?} {:?}", here.homes, here.system);
    }

    #[test]
    fn free_space_is_filled_and_released() {
        let t = tempfile::tempdir().unwrap();
        let Some(mount) = volume_of(t.path()) else {
            return eprintln!("no volume for the temp folder; skipped");
        };
        let limit = 32 * 1024 * 1024;
        let o = fill_free_space(&mount, limit, &mut |_| {}, &AtomicBool::new(false)).unwrap();
        assert!(o.clean());
        assert_eq!(o.bytes_written, limit);
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        for dir in [mount, home] {
            let left = fs::read_dir(dir).unwrap().flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with(".lastwrite-")).count();
            assert_eq!(left, 0);
        }
    }
}

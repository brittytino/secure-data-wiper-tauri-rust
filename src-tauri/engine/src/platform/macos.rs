use super::unix::UnixDevice;
use crate::raw::Device;
use crate::Drive;
use anyhow::{bail, Context, Result};
use plist::{Dictionary, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Child, Command, Stdio};

pub use super::unix::is_admin;

fn diskutil(args: &[&str]) -> Result<Dictionary> {
    let o = Command::new("/usr/sbin/diskutil").args(args).output().context("diskutil did not start")?;
    if !o.status.success() {
        bail!("diskutil {} failed: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim());
    }
    Value::from_reader(std::io::Cursor::new(o.stdout))?
        .into_dictionary()
        .context("diskutil gave an answer that could not be read")
}
fn text(d: &Dictionary, k: &str) -> String {
    d.get(k).and_then(|v| v.as_string()).unwrap_or("").trim().to_string()
}
fn flag(d: &Dictionary, k: &str) -> Option<bool> {
    d.get(k).and_then(|v| v.as_boolean())
}
fn list<'a>(d: &'a Dictionary, k: &str) -> impl Iterator<Item = &'a Value> {
    d.get(k).and_then(|v| v.as_array()).into_iter().flatten()
}
fn dicts<'a>(d: &'a Dictionary, k: &str) -> impl Iterator<Item = &'a Dictionary> {
    list(d, k).filter_map(|v| v.as_dictionary())
}
/// "disk4s2" -> "disk4"
fn whole(id: &str) -> String {
    let digits: String = id.trim_start_matches("disk").chars().take_while(|c| c.is_ascii_digit()).collect();
    format!("disk{digits}")
}

/// The physical disks macOS is running from.
fn system_disks() -> Result<Vec<String>> {
    let info = diskutil(&["info", "-plist", "/"])?;
    let mut v: Vec<String> =
        dicts(&info, "APFSPhysicalStores").map(|s| whole(&text(s, "APFSPhysicalStore"))).collect();
    if v.is_empty() {
        v.push(whole(&text(&info, "ParentWholeDisk")));
    }
    if v.iter().any(|d| d == "disk") {
        bail!("Could not work out which drive macOS runs from, so no drive can be erased safely.");
    }
    Ok(v)
}

/// diskutil leaves out serial numbers; the system profiler has them.
fn serials() -> HashMap<String, String> {
    use serde_json::Value as Json;
    fn visit(v: &Json, inherited: &str, out: &mut HashMap<String, String>) {
        match v {
            Json::Object(m) => {
                let own = m.iter().find(|(k, _)| k.contains("serial"))
                    .and_then(|(_, v)| v.as_str()).unwrap_or(inherited);
                if let Some(b) = m.get("bsd_name").and_then(|b| b.as_str()) {
                    out.entry(b.into()).or_insert_with(|| own.trim().into());
                }
                m.values().for_each(|c| visit(c, own, out));
            }
            Json::Array(a) => a.iter().for_each(|c| visit(c, inherited, out)),
            _ => {}
        }
    }
    let mut out = HashMap::new();
    let run = Command::new("/usr/sbin/system_profiler")
        .args(["-json", "SPUSBDataType", "SPUSBHostDataType", "SPNVMeDataType", "SPSerialATADataType"])
        .output();
    if let Some(v) = run.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()) {
        visit(&v, "", &mut out);
    }
    out
}

pub fn list_drives() -> Result<Vec<Drive>> {
    let system = system_disks()?;
    let serials = serials();
    let images = super::images_allowed();
    let all = diskutil(&["list", "-plist"])?;
    let physical = diskutil(&["list", "-plist", "physical"])?;
    let ids = |d| list(d, "WholeDisks").filter_map(|v| v.as_string()).map(String::from).collect::<Vec<_>>();
    let physical = ids(&physical);

    // Volumes sit on the disk itself, or in an APFS container stored on it
    let mut mounts: HashMap<String, Vec<String>> = HashMap::new();
    for d in dicts(&all, "AllDisksAndPartitions") {
        let mut homes: Vec<String> =
            dicts(d, "APFSPhysicalStores").map(|s| whole(&text(s, "DeviceIdentifier"))).collect();
        if homes.is_empty() {
            homes.push(text(d, "DeviceIdentifier"));
        }
        for m in std::iter::once(d).chain(dicts(d, "Partitions")).chain(dicts(d, "APFSVolumes")) {
            let at = text(m, "MountPoint");
            if !at.is_empty() {
                homes.iter().for_each(|h| mounts.entry(h.clone()).or_default().push(at.clone()));
            }
        }
    }

    let mut out = vec![];
    for id in ids(&all) {
        let is_physical = physical.contains(&id);
        if !is_physical && !images {
            continue;
        }
        let Ok(info) = diskutil(&["info", "-plist", &id]) else { continue };
        let bus = text(&info, "BusProtocol");
        let size = ["TotalSize", "Size"].iter()
            .find_map(|k| info.get(k).and_then(|v| v.as_unsigned_integer())).unwrap_or(0);
        if size == 0 || !is_physical && bus != "Disk Image" {
            continue;
        }
        let blocked = if system.contains(&id) {
            Some("macOS is running from this drive.".into())
        } else if flag(&info, "WritableMedia") == Some(false) {
            Some("This drive is write-protected.".into())
        } else {
            None
        };
        let media = match (flag(&info, "SolidState"), flag(&info, "RemovableMedia")) {
            (Some(true), _) => "ssd",
            (_, Some(true)) => "flash",
            (Some(false), _) if bus.contains("SATA") => "hdd",
            _ => "unknown",
        };
        let name = text(&info, "MediaName");
        out.push(Drive {
            path: format!("/dev/{id}"),
            model: if name.is_empty() { id.clone() } else { name },
            serial: serials.get(&id).cloned().unwrap_or_default(),
            size_bytes: size,
            media: media.into(),
            bus: bus.to_lowercase(),
            mounts: mounts.remove(&id).unwrap_or_default(),
            blocked,
        });
    }
    Ok(out)
}

fn sync(f: &File) -> std::io::Result<()> {
    // DKIOCSYNCHRONIZECACHE, _IO('d', 22)
    // SAFETY: the request takes no argument.
    if unsafe { libc::ioctl(f.as_raw_fd(), 0x2000_6416) } == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        // Disk images and some USB bridges have no cache to flush
        Some(libc::ENOTTY | libc::ENOTSUP | libc::EINVAL) => Ok(()),
        _ => Err(e),
    }
}

pub fn open_drive(d: &Drive) -> Result<Box<dyn Device>> {
    let o = Command::new("/usr/sbin/diskutil").args(["unmountDisk", &d.path]).output()?;
    if !o.status.success() {
        bail!("macOS could not unmount the drive, so it was left alone. Close anything using it and try again.");
    }
    // The raw node skips the buffer cache
    let raw = d.path.replace("/dev/disk", "/dev/rdisk");
    let file = OpenOptions::new().read(true).write(true)
        .custom_flags(libc::O_EXLOCK | libc::O_NONBLOCK)
        .open(&raw)
        .with_context(|| format!("Could not open {raw}"))?;
    Ok(Box::new(UnixDevice { file, size: d.size_bytes, sync }))
}

pub fn rescan(_: &Drive) {}

/// Starts this program again as root, through the macOS password prompt.
pub fn spawn_elevated(args: &[String]) -> Result<Child> {
    let script = r#"on run argv
set cmd to ""
repeat with a in argv
set cmd to cmd & quoted form of (a as text) & " "
end repeat
do shell script cmd with prompt "Lastwrite needs administrator rights to overwrite a whole drive." with administrator privileges
end run"#;
    Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .arg(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("The macOS password prompt did not open")
}

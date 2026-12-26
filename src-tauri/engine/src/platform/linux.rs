use super::unix::UnixDevice;
use crate::raw::Device;
use crate::Drive;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Child, Command, Stdio};

pub use super::unix::is_admin;

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}
fn yes(v: &Value) -> bool {
    *v == true || *v == 1 || *v == "1"
}

fn collect(node: &Value, mounts: &mut Vec<String>, zfs: &mut bool) {
    if let Some(a) = node["mountpoints"].as_array() {
        mounts.extend(a.iter().filter_map(|m| m.as_str()).map(String::from));
    }
    *zfs |= node["fstype"] == "zfs_member";
    for c in node["children"].as_array().into_iter().flatten() {
        collect(c, mounts, zfs);
    }
}

/// Where a desktop or a person mounts removable drives. A drive mounted
/// anywhere else counts as part of the running system.
fn removable_mount(m: &str) -> bool {
    ["/media/", "/run/media/", "/mnt/"].iter().any(|p| m.starts_with(p)) || m == "/mnt"
}

pub fn parse(json: &str, images: bool) -> Result<Vec<Drive>> {
    let v: Value = serde_json::from_str(json).context("lsblk gave an answer that could not be read")?;
    let mut out = vec![];
    for d in v["blockdevices"].as_array().into_iter().flatten() {
        let name = text(&d["name"]);
        let kind = text(&d["type"]);
        let size = d["size"].as_u64().or_else(|| text(&d["size"]).parse().ok()).unwrap_or(0);
        let real = kind == "disk" && !name.starts_with("zram") && !name.starts_with("ram");
        if size == 0 || !(real || images && kind == "loop") {
            continue;
        }
        let (mut mounts, mut zfs) = (vec![], false);
        collect(d, &mut mounts, &mut zfs);
        mounts.sort();
        mounts.dedup();
        let blocked = if mounts.iter().any(|m| m == "/") {
            Some("Linux is running from this drive.".into())
        } else if let Some(m) = mounts.iter().find(|m| !removable_mount(m)) {
            Some(match m.as_str() {
                "[SWAP]" => "This drive holds swap space that is in use.".into(),
                m => format!("The system is using this drive at {m}. Unmount it first."),
            })
        } else if zfs {
            Some("This drive belongs to a ZFS pool. Export the pool first.".into())
        } else if yes(&d["ro"]) {
            Some("This drive is write-protected.".into())
        } else {
            None
        };
        let bus = text(&d["tran"]);
        let media = match (bus.as_str(), yes(&d["rm"]), yes(&d["rota"])) {
            ("usb", true, _) => "flash",
            // USB bridges report whatever they like about rotation
            ("usb", false, _) => "unknown",
            (_, _, true) => "hdd",
            _ => "ssd",
        };
        let model = format!("{} {}", text(&d["vendor"]), text(&d["model"])).trim().to_string();
        out.push(Drive {
            path: text(&d["path"]),
            model: if model.is_empty() { name } else { model },
            serial: text(&d["serial"]),
            size_bytes: size,
            media: media.into(),
            bus,
            mounts,
            blocked,
        });
    }
    Ok(out)
}

pub fn list_drives() -> Result<Vec<Drive>> {
    let out = Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,SIZE,VENDOR,MODEL,SERIAL,TRAN,ROTA,RM,RO,TYPE,FSTYPE,MOUNTPOINTS"])
        .output()
        .context("lsblk is needed to list drives, and was not found")?;
    if !out.status.success() {
        bail!("lsblk failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    parse(&String::from_utf8_lossy(&out.stdout), super::images_allowed())
}

pub fn open_drive(d: &Drive) -> Result<Box<dyn Device>> {
    // Deepest first, for mounts inside mounts
    for m in d.mounts.iter().rev() {
        let o = Command::new("umount").arg("--").arg(m).output()?;
        if !o.status.success() {
            bail!("{m} is in use, so the drive was left alone. Close anything using it and try again.");
        }
    }
    let open = |extra| OpenOptions::new().read(true).write(true).custom_flags(libc::O_EXCL | extra).open(&d.path);
    // O_EXCL on a block device fails if anything else holds it
    let file = match open(libc::O_DIRECT) {
        Err(e) if e.raw_os_error() == Some(libc::EINVAL) => open(0),
        r => r,
    }
    .map_err(|e| match e.raw_os_error() {
        Some(libc::EBUSY) => anyhow::anyhow!(
            "{} is in use by another program or a RAID/LVM volume. Nothing was erased.", d.path),
        _ => anyhow::anyhow!("Could not open {}: {e}", d.path),
    })?;
    Ok(Box::new(UnixDevice { file, size: d.size_bytes, sync: |f| f.sync_all() }))
}

pub fn rescan(d: &Drive) {
    let _ = Command::new("blockdev").args(["--rereadpt", &d.path]).output();
}

/// Starts this program again as root, through the desktop's password prompt.
pub fn spawn_elevated(args: &[String]) -> Result<Child> {
    // Root cannot see inside the user's AppImage mount, so run the image itself
    let exe = match std::env::var_os("APPIMAGE") {
        Some(p) => p.into(),
        None => std::env::current_exe()?,
    };
    Command::new("pkexec")
        .arg("--disable-internal-agent")
        .arg(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Erasing a drive needs administrator rights, which Lastwrite asks for through pkexec (polkit). It is not installed")
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = r#"{"blockdevices":[
     {"name":"nvme0n1","path":"/dev/nvme0n1","size":512110190592,"vendor":null,"model":"WD SN740","serial":"X1","tran":"nvme","rota":false,"rm":false,"ro":false,"type":"disk","fstype":null,"mountpoints":[null],
      "children":[{"name":"p1","type":"part","fstype":"crypto_LUKS","mountpoints":[null],"children":[{"name":"root","type":"crypt","fstype":"ext4","mountpoints":["/"]}]}]},
     {"name":"sdb","path":"/dev/sdb","size":32000000000,"vendor":"Kingston","model":"DataTraveler","serial":"K9","tran":"usb","rota":true,"rm":true,"ro":false,"type":"disk","fstype":null,"mountpoints":[null],
      "children":[{"name":"sdb1","type":"part","fstype":"vfat","mountpoints":["/run/media/a/STICK"]}]},
     {"name":"sdc","path":"/dev/sdc","size":4000000000,"model":"Swap","serial":null,"tran":"sata","rota":true,"rm":false,"ro":false,"type":"disk","fstype":"swap","mountpoints":["[SWAP]"]},
     {"name":"sdd","path":"/dev/sdd","size":4000000000,"model":"Pool","serial":null,"tran":"sata","rota":true,"rm":false,"ro":false,"type":"disk","fstype":null,"mountpoints":[null],
      "children":[{"name":"sdd1","type":"part","fstype":"zfs_member","mountpoints":[null]}]},
     {"name":"sr0","path":"/dev/sr0","size":1,"type":"rom","mountpoints":[null]},
     {"name":"loop0","path":"/dev/loop0","size":1,"type":"loop","mountpoints":[null]}]}"#;

    #[test]
    fn only_the_stick_is_erasable() {
        let d = parse(SAMPLE, false).unwrap();
        assert_eq!(d.len(), 4);
        // Root inside LUKS inside a partition still protects the whole drive
        assert!(d[0].blocked.as_ref().unwrap().contains("running from"));
        assert_eq!(d[1].blocked, None);
        assert_eq!((d[1].media.as_str(), d[1].model.as_str()), ("flash", "Kingston DataTraveler"));
        assert!(d[2].blocked.as_ref().unwrap().contains("swap"));
        assert!(d[3].blocked.as_ref().unwrap().contains("ZFS"));
    }
}

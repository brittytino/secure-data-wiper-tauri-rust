use crate::raw::Device;
use crate::Drive;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::*;
use windows_sys::Win32::System::Threading::WaitForSingleObject;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::UI::Shell::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;

const LIST: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$media = @{}
try { Get-PhysicalDisk | ForEach-Object { $media[[string]$_.DeviceId] = [string]$_.MediaType } } catch {}
$rows = @(Get-Disk | ForEach-Object {
  $n = $_.Number
  $m = @(Get-Partition -DiskNumber $n -ErrorAction SilentlyContinue |
    Where-Object { [int]$_.DriveLetter -ne 0 } | ForEach-Object { [string]$_.DriveLetter + ':\' })
  [pscustomobject]@{ number = $n; model = [string]$_.FriendlyName; serial = [string]$_.SerialNumber
    size = [uint64]$_.Size; bus = [string]$_.BusType; system = [bool]($_.IsBoot -or $_.IsSystem)
    readonly = [bool]$_.IsReadOnly; media = [string]$media[[string]$n]; mounts = $m }
})
ConvertTo-Json -InputObject $rows -Depth 4 -Compress
"#;

fn system_root() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())
}

fn powershell(script: &str) -> Result<String> {
    let o = Command::new(format!("{}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", system_root()))
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("PowerShell did not start")?;
    if !o.status.success() {
        bail!("Windows could not list the drives: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim_start_matches('\u{feff}').trim().to_string())
}

pub fn list_drives() -> Result<Vec<Drive>> {
    let rows: Vec<Value> = serde_json::from_str(&powershell(LIST)?)?;
    // Belt and braces: also ask the kernel which disks hold the Windows folder
    let windows = disks_of(&format!("\\\\.\\{}", &system_root()[..2]))
        .context("Could not work out which drive Windows runs from, so no drive can be erased safely")?;
    let s = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
    let mut out = vec![];
    for r in rows {
        let Some(n) = r["number"].as_u64() else { continue };
        let size = r["size"].as_u64().unwrap_or(0);
        let bus = s(&r["bus"]);
        if size == 0 || bus == "File Backed Virtual" && !super::images_allowed() {
            continue;
        }
        let blocked = if r["system"] == true || windows.contains(&(n as u32)) {
            Some("Windows is running from this drive.".into())
        } else if r["readonly"] == true {
            Some("This drive is write-protected.".into())
        } else {
            None
        };
        let media = match s(&r["media"]).as_str() {
            "SSD" => "ssd",
            "HDD" => "hdd",
            _ => "unknown",
        };
        out.push(Drive {
            path: format!("\\\\.\\PhysicalDrive{n}"),
            model: s(&r["model"]),
            serial: s(&r["serial"]).trim_end_matches('.').into(),
            size_bytes: size,
            media: media.into(),
            bus: bus.to_lowercase(),
            mounts: r["mounts"].as_array().into_iter().flatten().map(s).collect(),
            blocked,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn ioctl(f: &File, code: u32, out: &mut [u64]) -> io::Result<()> {
    let mut got = 0u32;
    let ptr = if out.is_empty() { std::ptr::null_mut() } else { out.as_mut_ptr().cast() };
    // SAFETY: the output pointer and length describe `out`; there is no input.
    let ok = unsafe {
        DeviceIoControl(
            f.as_raw_handle() as HANDLE, code, std::ptr::null(), 0,
            ptr, std::mem::size_of_val(out) as u32, &mut got, std::ptr::null_mut(),
        )
    };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The disk numbers a volume lives on. Needs no rights, since it opens for
/// neither reading nor writing.
fn disks_of(volume: &str) -> io::Result<Vec<u32>> {
    let f = OpenOptions::new().access_mode(0).share_mode(SHARE).open(volume)?;
    // VOLUME_DISK_EXTENTS: a u32 count, padding, then 24-byte extents that
    // each begin with a u32 disk number
    let mut buf = [0u64; 1 + 3 * 64];
    ioctl(&f, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &mut buf)?;
    let n = (buf[0] as u32 as usize).min(64);
    Ok((0..n).map(|i| buf[1 + 3 * i] as u32).collect())
}

fn volumes() -> Vec<String> {
    let mut out = vec![];
    let mut name = [0u16; 260];
    let text = |b: &[u16]| {
        let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        // Without the trailing slash it names the volume, not its root folder
        String::from_utf16_lossy(&b[..n]).trim_end_matches('\\').to_string()
    };
    // SAFETY: the buffer outlives the calls and its true length is given.
    unsafe {
        let h = FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32);
        if h == INVALID_HANDLE_VALUE {
            return out;
        }
        loop {
            out.push(text(&name));
            if FindNextVolumeW(h, name.as_mut_ptr(), name.len() as u32) == 0 {
                break;
            }
        }
        FindVolumeClose(h);
    }
    out
}

struct WinDevice {
    file: File,
    size: u64,
    /// Held to keep Windows from remounting the volumes while we write
    _locks: Vec<File>,
}

impl Device for WinDevice {
    fn size(&self) -> u64 {
        self.size
    }
    fn write_at(&mut self, off: u64, buf: &[u8]) -> io::Result<()> {
        match self.file.seek_write(buf, off)? {
            n if n == buf.len() => Ok(()),
            _ => Err(io::ErrorKind::WriteZero.into()),
        }
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        match self.file.seek_read(buf, off)? {
            n if n == buf.len() => Ok(()),
            _ => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self.file.sync_all() {
            // Some USB bridges have no flush command. Writes are write-through anyway.
            Err(e) if matches!(e.raw_os_error(), Some(1 | 50)) => Ok(()),
            r => r,
        }
    }
}

pub fn open_drive(d: &Drive) -> Result<Box<dyn Device>> {
    let n: u32 = d.path.trim_start_matches("\\\\.\\PhysicalDrive").parse().context("Not a drive path")?;
    let mut locks = vec![];
    for v in volumes() {
        let Ok(on) = disks_of(&v) else { continue };
        if !on.contains(&n) {
            continue;
        }
        if on.iter().any(|x| *x != n) {
            bail!("A volume on this drive also spans another drive. Remove that volume in Disk Management first.");
        }
        let f = OpenOptions::new().read(true).write(true).share_mode(SHARE).open(&v)
            .context("Could not open a volume on the drive")?;
        // Explorer and virus scanners hold volumes for moments at a time
        let mut tries = 0;
        while let Err(e) = ioctl(&f, FSCTL_LOCK_VOLUME, &mut []) {
            tries += 1;
            if tries == 20 {
                bail!("Another program is using this drive, so it was left alone. Close it and try again. ({e})");
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        ioctl(&f, FSCTL_DISMOUNT_VOLUME, &mut []).context("Windows did not release the drive")?;
        locks.push(f);
    }
    let file = OpenOptions::new().read(true).write(true).share_mode(SHARE)
        .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH)
        .open(&d.path)
        .with_context(|| format!("Could not open {}", d.path))?;
    let mut len = [0u64; 1];
    ioctl(&file, IOCTL_DISK_GET_LENGTH_INFO, &mut len).context("Could not read the drive's size")?;
    Ok(Box::new(WinDevice { file, size: len[0], _locks: locks }))
}

pub fn rescan(d: &Drive) {
    if let Ok(f) = OpenOptions::new().read(true).write(true).share_mode(SHARE).open(&d.path) {
        let _ = ioctl(&f, IOCTL_DISK_UPDATE_PROPERTIES, &mut []);
    }
}

pub fn is_admin() -> bool {
    // SAFETY: takes no arguments.
    unsafe { IsUserAnAdmin() != 0 }
}

pub struct Child(OwnedHandle);
impl Child {
    /// Some(_) once the process has ended.
    pub fn try_wait(&mut self) -> io::Result<Option<()>> {
        // SAFETY: the handle is owned by self and still open.
        let r = unsafe { WaitForSingleObject(self.0.as_raw_handle() as HANDLE, 0) };
        Ok((r == WAIT_OBJECT_0).then_some(()))
    }
}

/// Starts this program again as administrator, through the UAC prompt.
pub fn spawn_elevated(args: &[String]) -> Result<Child> {
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let exe = wide(std::env::current_exe()?.as_os_str());
    // Our own arguments: a fixed word, a number and a hex token, so no quoting
    let params = wide(args.join(" ").as_ref());
    let verb = wide("runas".as_ref());
    // SAFETY: all-zero is valid for this struct, and the strings outlive the call.
    let process = unsafe {
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS;
        i.lpVerb = verb.as_ptr();
        i.lpFile = exe.as_ptr();
        i.lpParameters = params.as_ptr();
        if ShellExecuteExW(&mut i) == 0 || i.hProcess.is_null() {
            bail!("Administrator rights were not given. Nothing was erased.");
        }
        OwnedHandle::from_raw_handle(i.hProcess as _)
    };
    Ok(Child(process))
}

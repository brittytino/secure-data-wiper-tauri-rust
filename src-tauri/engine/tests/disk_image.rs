//! Runs the whole path against a 64 MB disk image that the test creates: the
//! operating system's own tools format and mount it, then it is listed,
//! erased and inspected from outside.
//!
//! For throwaway CI machines only. It needs administrator rights, and does
//! nothing unless LASTWRITE_TEST_IMAGES is set. The only drive it ever hands
//! to the eraser is one that carries the marker file it wrote itself.

use lastwrite_engine::{platform, worker, Drive, Job, Method};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

const SECRET: &[u8] = b"LASTWRITE-TEST-SECRET-9417";
const SIZE: u64 = 64 * 1024 * 1024;

fn sh(cmd: &str, args: &[&str]) -> String {
    let o = Command::new(cmd).args(args).output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
    assert!(o.status.success(), "{cmd} {args:?}\n{text}\n{}", String::from_utf8_lossy(&o.stderr));
    text
}

struct Image {
    dir: tempfile::TempDir,
    /// The device, where the OS says so when attaching
    path: Option<String>,
}

#[cfg(target_os = "linux")]
impl Image {
    fn attach() -> (Self, String) {
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("disk.img");
        std::fs::File::create(&img).unwrap().set_len(SIZE).unwrap();
        let path = sh("losetup", &["-f", "--show", img.to_str().unwrap()]);
        sh("mkfs.ext4", &["-q", &path]);
        std::fs::create_dir_all("/mnt/lwtest").unwrap();
        sh("mount", &[&path, "/mnt/lwtest"]);
        (Image { dir, path: Some(path) }, "/mnt/lwtest".into())
    }
    fn contents(&self) -> Vec<u8> {
        std::fs::read(self.dir.path().join("disk.img")).unwrap()
    }
}
#[cfg(target_os = "linux")]
impl Drop for Image {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg("/mnt/lwtest").output();
        let _ = Command::new("losetup").args(["-d", self.path.as_ref().unwrap()]).output();
    }
}

#[cfg(target_os = "macos")]
impl Image {
    fn attach() -> (Self, String) {
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("disk.dmg");
        let img = img.to_str().unwrap();
        sh("hdiutil", &["create", "-size", "64m", "-fs", "HFS+", "-volname", "LWTEST", "-layout", "GPTSPUD", "-type", "UDIF", img]);
        let out = sh("hdiutil", &["attach", "-nobrowse", img]);
        let path = out.split_whitespace().next().unwrap().to_string();
        (Image { dir, path: Some(path) }, "/Volumes/LWTEST".into())
    }
    fn contents(&self) -> Vec<u8> {
        std::fs::read(self.dir.path().join("disk.dmg")).unwrap()
    }
}
#[cfg(target_os = "macos")]
impl Drop for Image {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil").args(["detach", "-force", self.path.as_ref().unwrap()]).output();
    }
}

#[cfg(windows)]
impl Image {
    fn diskpart(&self, body: &str) -> String {
        let f = self.dir.path().join("script.txt");
        std::fs::write(&f, body.replace("IMG", self.dir.path().join("disk.vhd").to_str().unwrap())).unwrap();
        let o = Command::new("diskpart").args(["/s", f.to_str().unwrap()]).output().unwrap();
        let text = String::from_utf8_lossy(&o.stdout).to_string();
        println!("{text}");
        text
    }
    fn attach() -> (Self, String) {
        let i = Image { dir: tempfile::tempdir().unwrap(), path: None };
        i.diskpart("create vdisk file=\"IMG\" maximum=64 type=fixed\r\nattach vdisk\r\ncreate partition primary\r\nformat fs=ntfs quick label=LWTEST\r\nassign letter=W\r\n");
        (i, "W:\\".into())
    }
    fn contents(&self) -> Vec<u8> {
        self.diskpart("select vdisk file=\"IMG\"\r\ndetach vdisk\r\n");
        // Reading needs it detached. Windows may have done that by itself once
        // the last volume was gone, so only the read below decides.
        std::fs::read(self.dir.path().join("disk.vhd")).unwrap()
    }
}

#[test]
fn a_mounted_drive_is_erased_and_read_back() {
    if std::env::var_os("LASTWRITE_TEST_IMAGES").is_none() {
        return eprintln!("skipped: only for throwaway CI machines, see the top of this file");
    }
    assert!(platform::is_admin(), "this test needs administrator rights");

    let before = platform::list_drives().unwrap();
    println!("{before:#?}");
    assert!(
        before.iter().any(|d| d.blocked.as_deref().is_some_and(|b| b.contains("running from"))),
        "the machine's own drive is recognised"
    );

    let (img, mount) = Image::attach();
    std::fs::write(Path::new(&mount).join("secret.txt"), SECRET).unwrap();
    if cfg!(unix) {
        sh("sync", &[]);
    }

    // Our image is the one drive that was not there before, has our size and
    // holds our marker file
    let new: Vec<Drive> = platform::list_drives().unwrap().into_iter()
        .filter(|d| !before.iter().any(|b| b.path == d.path)).collect();
    println!("{new:#?}");
    assert_eq!(new.len(), 1);
    let drive = new[0].clone();
    if let Some(p) = &img.path {
        assert_eq!(&drive.path, p);
    }
    assert!(drive.size_bytes <= SIZE);
    assert_eq!(drive.blocked, None);
    assert_eq!(drive.mounts.len(), 1);
    assert_eq!(std::fs::read(Path::new(&drive.mounts[0]).join("secret.txt")).unwrap(), SECRET);

    // Through the same conversation the app has with its elevated helper
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = std::thread::spawn(move || worker::helper(port, "tok"));
    let job = Job::Drive { drive: drive.clone(), method: Method::Zero };
    let mut seen = vec![];
    let no = AtomicBool::new(false);
    let out = worker::converse(&listener, "tok", &job, &mut |p| seen.push(p), &no, &mut || Ok(false)).unwrap();
    h.join().unwrap().unwrap();

    assert!(out.clean(), "{out:?}");
    assert_eq!(out.bytes_verified, drive.size_bytes);
    assert!(seen.iter().any(|p| p.phase == "verify"));
    let last = seen.last().unwrap();
    assert_eq!(last.job_done, last.job_total);

    // Look at the image file itself, not through our own reader
    let after = img.contents();
    assert!(after.len() as u64 >= drive.size_bytes);
    assert!(!after.windows(SECRET.len()).any(|w| w == SECRET), "the secret is gone");
    assert!(after[..drive.size_bytes as usize].iter().all(|b| *b == 0), "every byte is zero");
}

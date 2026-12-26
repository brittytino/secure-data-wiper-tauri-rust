use crate::raw::Device;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

pub struct UnixDevice {
    pub file: File,
    pub size: u64,
    pub sync: fn(&File) -> io::Result<()>,
}

impl Device for UnixDevice {
    fn size(&self) -> u64 {
        self.size
    }
    fn write_at(&mut self, off: u64, buf: &[u8]) -> io::Result<()> {
        self.file.write_all_at(buf, off)
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.file.read_exact_at(buf, off)
    }
    fn flush(&mut self) -> io::Result<()> {
        (self.sync)(&self.file)
    }
}

pub fn is_admin() -> bool {
    // SAFETY: takes no arguments and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

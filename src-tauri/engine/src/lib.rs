//! The erase engine. Nothing in here knows about the user interface, so the
//! same code runs in the app, in the elevated helper and in the tests.

pub mod cert;
pub mod files;
pub mod pdf;
pub mod platform;
pub mod raw;
pub mod worker;

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Drive {
    /// What the OS calls it: /dev/sdb, /dev/disk4, \\.\PhysicalDrive2
    pub path: String,
    pub model: String,
    pub serial: String,
    pub size_bytes: u64,
    /// "usb", "sata", "nvme", ...
    pub bus: String,
    /// "ssd", "hdd", "flash" or "unknown"
    pub media: String,
    pub mounts: Vec<String>,
    /// Set when the drive must not be erased, with the reason to show.
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// One pass of zeros
    Zero,
    /// One pass of ChaCha20 output
    Random,
    /// Zeros, ones, then random
    Three,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    Byte(u8),
    Random,
}

impl Method {
    pub fn passes(self) -> &'static [Pattern] {
        match self {
            Method::Zero => &[Pattern::Byte(0)],
            Method::Random => &[Pattern::Random],
            Method::Three => &[Pattern::Byte(0), Pattern::Byte(0xFF), Pattern::Random],
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            Method::Zero => "1 pass, zeros",
            Method::Random => "1 pass, random data",
            Method::Three => "3 passes, zeros / ones / random",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Job {
    Drive { drive: Drive, method: Method },
    Files { paths: Vec<String>, method: Method },
    Space { mount: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Progress(Progress),
    Done { outcome: Outcome },
    Failed { message: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Progress {
    /// "write" or "verify"
    pub phase: String,
    pub pass: u32,
    pub passes: u32,
    /// Within the current phase
    pub done: u64,
    pub total: u64,
    /// Across the whole job
    pub job_done: u64,
    pub job_total: u64,
    pub bytes_per_sec: u64,
    pub detail: String,
}

/// What actually happened. This is the only input to a report's result.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub bytes_written: u64,
    pub bytes_verified: u64,
    /// Bytes that read back wrong, or could not be read at all
    pub mismatched_bytes: u64,
    /// Bytes the drive refused to write
    pub unwritable_bytes: u64,
    pub items: u64,
    pub problems: Vec<String>,
    pub cancelled: bool,
}

impl Outcome {
    pub fn clean(&self) -> bool {
        !self.cancelled
            && self.mismatched_bytes == 0
            && self.unwritable_bytes == 0
            && self.problems.is_empty()
    }
}

pub type Sink<'a> = &'a mut dyn FnMut(Progress);

/// Limits progress events to a rate a UI can use, and works out the speed.
pub struct Meter<'a> {
    sink: Sink<'a>,
    pub state: Progress,
    last: Instant,
    last_bytes: u64,
}

impl<'a> Meter<'a> {
    pub fn new(sink: Sink<'a>, job_total: u64, passes: u32) -> Self {
        Meter {
            sink,
            state: Progress { passes, job_total, ..Default::default() },
            last: Instant::now(),
            last_bytes: 0,
        }
    }
    pub fn phase(&mut self, phase: &str, pass: u32, total: u64) {
        self.state.phase = phase.into();
        self.state.pass = pass;
        self.state.done = 0;
        self.state.total = total;
        self.emit();
    }
    pub fn advance(&mut self, n: u64) {
        self.state.done += n;
        self.state.job_done += n;
        let secs = self.last.elapsed().as_secs_f64();
        if self.last.elapsed() >= Duration::from_millis(200) {
            let now = (self.state.job_done - self.last_bytes) as f64 / secs;
            // Smoothed, so the time remaining does not jump about
            let old = self.state.bytes_per_sec as f64;
            let speed = if old == 0.0 { now } else { old * 0.85 + now * 0.15 };
            self.state.bytes_per_sec = speed as u64;
            self.last = Instant::now();
            self.last_bytes = self.state.job_done;
            self.emit();
        }
    }
    pub fn emit(&mut self) {
        (self.sink)(self.state.clone());
    }
}

pub fn cancelled(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

pub fn run(job: &Job, sink: Sink, cancel: &AtomicBool) -> anyhow::Result<Outcome> {
    match job {
        Job::Drive { drive, method } => raw::erase_drive(drive, *method, sink, cancel),
        Job::Files { paths, method } => files::erase_files(paths, *method, sink, cancel),
        Job::Space { mount } => files::fill_free_space(mount, u64::MAX, sink, cancel),
    }
}

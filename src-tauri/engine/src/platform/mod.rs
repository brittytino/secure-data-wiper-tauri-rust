//! Finding drives and opening them, one file per operating system.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
pub use windows::*;

/// Lets the CI test use a disk image. Images are hidden from people, because an
/// image is a file and is better erased as one.
fn images_allowed() -> bool {
    std::env::var_os("LASTWRITE_TEST_IMAGES").is_some()
}

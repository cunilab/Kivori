//! Physical USB socket identity shared by a serial device and its bootloader disk.

#[derive(Debug, PartialEq, Eq)]
pub(super) struct UsbSocket(pub(super) String);

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub(super) use linux::{drive, port};
#[cfg(target_os = "macos")]
pub(super) use macos::{drive, port};
#[cfg(windows)]
pub(super) use windows::{drive, port};

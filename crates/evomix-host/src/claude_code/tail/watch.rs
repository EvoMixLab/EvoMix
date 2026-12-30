//! The platform's file notifications for one folder and, once it exists, one file in it.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub(crate) use linux::Watcher;
#[cfg(target_os = "macos")]
pub(crate) use macos::Watcher;

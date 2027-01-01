use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{build_settings_json, search_curl};

/// A folder name that is not valid UTF-8, which the file system accepts on Linux and macOS.
fn folder_outside_utf8() -> &'static OsStr {
    OsStr::from_bytes(b"folder-\xff")
}

fn write_curl(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let curl = dir.join("curl");
    std::fs::write(&curl, b"#!/bin/sh\n")?;
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755))
}

#[test]
fn a_temporary_folder_outside_utf8_names_tmpdir_as_the_reason() -> io::Result<()> {
    let options = PathBuf::from("/tmp")
        .join(folder_outside_utf8())
        .join("session-start.curl");
    let error = build_settings_json(
        "http://127.0.0.1:9/hook/token",
        Duration::from_secs(60),
        &options,
    )
    .err()
    .ok_or_else(|| io::Error::other("a path outside UTF-8 was accepted"))?;
    let message = error.to_string();
    assert!(message.contains("TMPDIR"), "{message}");
    assert!(message.contains("Set TMPDIR"), "{message}");
    assert!(!message.contains('\u{fffd}'), "{message}");
    assert!(!message.contains("PATH"), "{message}");
    Ok(())
}

#[test]
fn the_first_curl_in_a_folder_outside_utf8_is_passed_over() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let unusable = root.path().join(folder_outside_utf8());
    let usable = root.path().join("usable");
    write_curl(&unusable)?;
    write_curl(&usable)?;
    let path_var = std::env::join_paths([&unusable, &usable]).map_err(io::Error::other)?;
    assert_eq!(
        search_curl(Some(path_var.as_os_str()))?,
        usable.join("curl")
    );
    Ok(())
}

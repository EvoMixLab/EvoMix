//! What tests use in place of a person's shell and agents. The tests of the app use it, too.

use std::io::{self, ErrorKind};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

/// The folder with the program that stands in for Codex.
pub fn programs() -> PathBuf {
    // The crate that is being tested can also be the one of the app.
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let here = |folder: &Path| folder.join("crates/evomix-host/tests/stand-in");
    let mut found = crate_folder.ancestors().map(here);
    let Some(programs) = found.find(|folder| folder.is_dir()) else {
        panic!("no stand-in above {}", crate_folder.display());
    };
    programs
}

/// Makes this file a login shell that finds only the programs in `programs`, and sets these
/// variables. Written again, it changes.
pub fn write_shell(file: &Path, programs: &Path, variables: &[(&str, &str)]) -> io::Result<()> {
    let path = programs.display().to_string();
    let variables = [&[("PATH", path.as_str())], variables].concat();
    let line = |(name, value): &(&str, &str)| {
        let value = value.replace('\'', r"'\''");
        format!("export {name}='{value}'\n")
    };
    let lines: String = variables.iter().map(line).collect();
    let mut name = file.as_os_str().to_owned();
    name.push(".variables");
    std::fs::write(name, lines)?;
    // A link, because Linux does not start a program for as long as anybody can write to its file.
    match symlink(self::programs().join("shell"), file) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

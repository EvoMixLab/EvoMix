use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use evomix_host::Environment;
use tempfile::TempDir;

use crate::TestResult;

/// Writes a program for the shell into this folder. Another process does it, because nobody can start a
/// file that is open for writing, and every program that a test starts meanwhile gets the open files.
pub fn program(folder: &Path, name: &str, script: &str) -> TestResult<PathBuf> {
    fs::create_dir_all(folder)?;
    let path = folder.join(name);
    let writes = r#"printf '#!/bin/sh\n%s\n' "$1" > "$0" && chmod 755 "$0""#;
    let mut shell = Command::new("/bin/sh");
    let written = shell.args(["-c", writes]).arg(&path).arg(script).status()?;
    assert!(written.success());
    Ok(path)
}

/// Starts a program in this folder, without the variables for Git of whoever runs the tests. In a hook or a
/// rebase, `GIT_DIR` would lead to their own repository.
pub fn start(program: &str, folder: &Path) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.current_dir(folder);
    command
}

/// The variables of a person who has these folders in their `PATH`.
pub fn with_path<Folder: AsRef<OsStr>>(
    folders: impl IntoIterator<Item = Folder>,
) -> TestResult<Environment> {
    let path = std::env::join_paths(folders)?;
    Ok([("PATH", path)].into_iter().collect())
}

/// A temporary folder with the home folder of a person, in which a test makes its repositories.
pub struct Lab {
    _folder: TempDir,
    /// Without links, because macOS has one in the path of its temporary folders.
    pub place: PathBuf,
    pub home: PathBuf,
}

impl Lab {
    pub fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let place = fs::canonicalize(folder.path())?;
        let home = place.join("people/me");
        fs::create_dir_all(&home)?;
        Ok(Self {
            _folder: folder,
            place,
            home,
        })
    }

    /// Runs the person's `git` in this folder, and returns what it prints.
    pub fn git(&self, folder: &Path, arguments: &[&str]) -> TestResult<String> {
        let output = self.git_command(folder).args(arguments).output()?;
        if !output.status.success() {
            let errors = String::from_utf8_lossy(&output.stderr);
            return Err(format!("git {arguments:?}: {errors}").into());
        }
        Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
    }

    pub fn git_command(&self, folder: &Path) -> Command {
        let mut command = start("git", folder);
        command
            .env("HOME", &self.home)
            .env_remove("XDG_CONFIG_HOME")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=Me", "-c", "user.email=me@example.com"])
            .args(["-c", "init.defaultBranch=main", "-c", "gc.auto=0"])
            .args(["-c", "protocol.file.allow=always"]);
        command
    }

    /// Makes a repository with one file and one commit.
    pub fn repository(&self, name: &str) -> TestResult<PathBuf> {
        let folder = self.place.join(name);
        fs::create_dir_all(&folder)?;
        self.git(&folder, &["init", "--quiet"])?;
        fs::write(folder.join("file.txt"), "one\n")?;
        self.commit(&folder)?;
        Ok(folder)
    }

    /// Changes a folder with the commands of a shell.
    pub fn shell(folder: &Path, script: &str) -> TestResult {
        let mut shell = start("/bin/sh", folder);
        let done = shell.args(["-e", "-c", script]).status()?;
        assert!(done.success(), "{script}");
        Ok(())
    }

    /// Commits everything in this repository.
    pub fn commit(&self, repository: &Path) -> TestResult {
        self.git(repository, &["add", "--all"])?;
        self.git(repository, &["commit", "--quiet", "--message", "work"])?;
        Ok(())
    }
}

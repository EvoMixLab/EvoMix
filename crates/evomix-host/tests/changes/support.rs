use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use evomix_host::Environment;
use evomix_host::changes::{
    Entry, FolderStore, Git, GitError, ObjectId, Root, Snapshot, SnapshotGap, repository_in,
};
use tempfile::TempDir;

use crate::TestResult;

/// Names that mean something to a shell, to Git, or to the eye.
pub const NAMES: [&str; 10] = [
    "with space.txt",
    "\"quoted\".txt",
    "line\nbreak.txt",
    "-rf",
    "..x",
    "ü.txt",
    "e\u{301}.txt",
    "\u{202e}txt.odd",
    ":(top)x",
    "*",
];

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
    /// Where EvoMix keeps its stores.
    pub data: PathBuf,
}

impl Lab {
    pub fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let place = fs::canonicalize(folder.path())?;
        let home = place.join("people/me");
        fs::create_dir_all(&home)?;
        Ok(Self {
            _folder: folder,
            data: place.join("data"),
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

    /// Older versions store each content in a file of its own.
    pub fn git_has_batches(&self) -> TestResult<bool> {
        let version = self.git(&self.place, &["version"])?;
        let words = version.split([' ', '.']);
        let mut numbers = words.filter_map(|word| word.parse().ok());
        Ok((numbers.next(), numbers.next()) >= (Some(2), Some(37)))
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

    /// The `git` of this person, as EvoMix finds it. Programs in `first` stand in front of all others.
    pub async fn found_git(&self, first: Option<&Path>) -> TestResult<Git> {
        let path = std::env::var_os("PATH").ok_or("no PATH")?;
        let folders = first.map(ToOwned::to_owned).into_iter();
        let path = std::env::join_paths(folders.chain(std::env::split_paths(&path)))?;
        let variables = [
            ("PATH", path.as_os_str()),
            ("HOME", self.home.as_os_str()),
            ("GIT_CONFIG_GLOBAL", OsStr::new("/dev/null")),
        ];
        Ok(Git::find(variables.into_iter().collect(), &self.home).await?)
    }

    /// The `git` of this person, which runs this script first whenever it gets this command.
    pub async fn git_with(&self, command: &str, script: &str) -> TestResult<Git> {
        let git = self.found_git(None).await?;
        let git = git.path().display();
        let script =
            format!(r#"case " $* " in *" {command} "*) {script};; esac; exec "{git}" "$@""#);
        let folder = self.place.join("first");
        program(&folder, "git", &script)?;
        self.found_git(Some(&folder)).await
    }

    /// Opens the store of this folder, which has a repository or none.
    pub async fn store(&self, folder: &Path) -> TestResult<FolderStore> {
        self.store_with(folder, self.found_git(None).await?).await
    }

    pub async fn store_with(&self, folder: &Path, git: Git) -> TestResult<FolderStore> {
        let root = Root {
            folder: folder.to_owned(),
            git: repository_in(folder).await?,
        };
        Ok(FolderStore::open(&self.data, root, git).await?)
    }

    /// The tree that Git itself would commit: everything is added in a copy of the repository.
    pub fn tree_of_git(&self, repository: &Path) -> TestResult<String> {
        let copy = tempfile::tempdir_in(&self.place)?;
        let same = copy.path().join("copy");
        self::copy(repository, &same)?;
        self.git(&same, &["add", "--all"])?;
        self.git(&same, &["write-tree"])
    }

    /// The folders of all stores, in no particular order.
    pub fn stores(&self) -> TestResult<Vec<PathBuf>> {
        let mut stores = Vec::new();
        for store in fs::read_dir(self.data.join("changes/folders"))? {
            stores.push(store?.path());
        }
        Ok(stores)
    }

    /// What a tree says of each path, without opening anything.
    pub fn entries(&self, tree: &ObjectId) -> TestResult<BTreeMap<String, Entry>> {
        let mut found = Err("no store has this tree".into());
        for store in self.stores()? {
            let arguments = ["ls-tree", "-r", "-z", "--full-tree", tree.as_str()];
            let listed = self.git(&store, &arguments);
            if let Ok(listed) = listed {
                found = Ok(listed);
            }
        }
        let listed: String = found.map_err(|error: Box<dyn std::error::Error>| error)?;
        let mut entries = BTreeMap::new();
        for line in listed.split_terminator('\0') {
            let (entry, path) = line.split_once('\t').ok_or("no path")?;
            let mut words = entry.split(' ');
            let mode = words.next().ok_or("no mode")?;
            let object = words.nth(1).and_then(ObjectId::parse).ok_or("no name")?;
            let mode = u32::from_str_radix(mode, 8)?;
            entries.insert(path.to_owned(), Entry { mode, object });
        }
        Ok(entries)
    }
}

/// What a snapshot holds: each path with its content as a text, with `-> ` before the target of a link and
/// `+x ` before a program.
pub async fn files(
    lab: &Lab,
    store: &FolderStore,
    tree: &ObjectId,
) -> TestResult<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for (path, entry) in lab.entries(tree)? {
        let text = String::from_utf8_lossy(&store.content(&entry).await?).into_owned();
        let text = match entry.mode {
            0o100_644 => text,
            0o100_755 => format!("+x {text}"),
            0o120_000 => format!("-> {text}"),
            mode => return Err(format!("{path} has the mode {mode:o}").into()),
        };
        files.insert(path, text);
    }
    Ok(files)
}

pub async fn snapshot_of(store: &FolderStore) -> Result<Snapshot, GitError> {
    store.snapshot().await
}

/// Takes a snapshot, which has to know everything, and returns its files.
pub async fn taken(lab: &Lab, store: &FolderStore) -> TestResult<BTreeMap<String, String>> {
    let (files, gaps) = taken_with_gaps(lab, store).await?;
    assert_eq!(gaps, []);
    Ok(files)
}

pub async fn taken_with_gaps(
    lab: &Lab,
    store: &FolderStore,
) -> TestResult<(BTreeMap<String, String>, Vec<SnapshotGap>)> {
    let snapshot = snapshot_of(store).await?;
    Ok((files(lab, store, &snapshot.tree).await?, snapshot.gaps))
}

/// Files as a test expects them.
pub fn expected(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = |(path, text): &(&str, &str)| ((*path).to_owned(), (*text).to_owned());
    files.iter().map(owned).collect()
}

/// Writes files into a folder, and makes the folders that they need.
pub fn write(folder: &Path, files: &[(&str, &str)]) -> TestResult {
    for (path, text) in files {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path, text)?;
    }
    Ok(())
}

/// Files with 4 KB of a text of their own, 20 in each folder.
pub fn fill(folder: &Path, count: usize, name: &str) -> TestResult {
    for number in 0..count {
        let path = format!("{}/{number}.txt", number / 20);
        let text = format!("This is a line of file {number} in {name}.\n").repeat(100);
        write(folder, &[(&path, &text)])?;
    }
    Ok(())
}

/// Copies a folder with everything in it. The files keep their times.
pub fn copy(folder: &Path, to: &Path) -> TestResult {
    let copied = Command::new("cp").arg("-Rp").args([folder, to]).status()?;
    assert!(copied.success());
    Ok(())
}

/// Changes who may do what with a file or folder.
pub fn allow(path: &Path, mode: u32) -> TestResult {
    Ok(fs::set_permissions(path, Permissions::from_mode(mode))?)
}

/// Puts a named pipe here.
pub fn pipe(path: &Path) -> TestResult {
    let made = Command::new("mkfifo").arg(path).status()?;
    assert!(made.success());
    Ok(())
}

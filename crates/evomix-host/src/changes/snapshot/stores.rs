use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use tempfile::NamedTempFile;

use super::FolderStore;
use super::disk::{is_missing, on_disk};
use super::index::Index;
use super::objects::Objects;
use crate::changes::{Git, GitError, ObjectId, Root, Settings};

/// The file with the label of a store.
const LABEL: &str = "folder";
/// The file in which Git looks for more places with contents.
const CONTENTS: &str = "objects/info/alternates";
/// With these, which count before all others, Git takes in a file as it is.
const ATTRIBUTES: &str = "* -text -ident -filter !working-tree-encoding\n";

type Shared = Arc<tokio::sync::Mutex<Option<Index>>>;

/// What is known of each store that was used since the start. Two sessions in a folder share it.
static USED: LazyLock<Mutex<HashMap<PathBuf, Shared>>> = LazyLock::new(Mutex::default);

/// Held while a store is made or found, or gets more places with contents.
static STORES: Mutex<()> = Mutex::new(());

impl FolderStore {
    /// Makes the store if there is none.
    pub async fn open(data: &Path, root: Root, git: Git) -> Result<Self, GitError> {
        let sha256 = Settings::read(&git, &root).await?.sha256;
        let (data, folder) = (data.to_owned(), root.folder.clone());
        let stores = data.join("changes/folders");
        let place = on_disk(&stores, move || {
            let _alone = STORES.lock().unwrap_or_else(PoisonError::into_inner);
            match find(&data, &label(&folder, sha256))? {
                Some(place) => Ok(place),
                None => make(&data, &folder, sha256),
            }
        });
        Ok(Self::at(place.await?, root.folder, git, sha256))
    }

    fn at(place: PathBuf, folder: PathBuf, git: Git, sha256: bool) -> Self {
        let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
        let known = Arc::clone(used.entry(place.clone()).or_default());
        Self {
            objects: Objects { git, place },
            folder,
            sha256,
            known,
        }
    }
}

/// What makes a folder a store for this one: the format of its contents, and the path.
fn label(folder: &Path, sha256: bool) -> Vec<u8> {
    let format: &[u8] = if sha256 { b"sha256 " } else { b"sha1 " };
    [format, folder.as_os_str().as_bytes()].concat()
}

/// One that nobody has finished making has no label.
fn find(data: &Path, label: &[u8]) -> io::Result<Option<PathBuf>> {
    let places = match fs::read_dir(data.join("changes/folders")) {
        Err(error) if is_missing(&error) => return Ok(None),
        places => places?,
    };
    for place in places {
        let place = place?.path();
        match fs::read(place.join(LABEL)) {
            Ok(text) if text == label => return Ok(Some(place)),
            Err(error) if !is_missing(&error) => return Err(error),
            _ => {}
        }
    }
    Ok(None)
}

fn make(data: &Path, folder: &Path, sha256: bool) -> io::Result<PathBuf> {
    let folders = data.join("changes/folders");
    let mut private = DirBuilder::new();
    private.recursive(true).mode(0o700).create(&folders)?;
    let store = tempfile::Builder::new()
        .prefix("")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(folders)?;
    let place = store.path();
    lay_out(place, sha256, None)?;
    fs::create_dir(place.join("roots"))?;
    fs::create_dir_all(place.join("taken/pack"))?;
    fs::create_dir_all(place.join("objects/info"))?;
    fs::write(place.join(CONTENTS), "../taken\n")?;
    fs::write(place.join("info/attributes"), ATTRIBUTES)?;
    // Before the label is there. If a power cut took one of them, Git would fail, or nobody could read what it
    // stores.
    for file in ["HEAD", "config", CONTENTS] {
        File::open(place.join(file))?.sync_all()?;
    }
    fs::write(place.join(LABEL), label(folder, sha256))?;
    Ok(store.keep())
}

/// Makes what Git needs to take a folder for a bare repository. Without the last commit, `git status` would
/// list every file as new.
pub(super) fn lay_out(place: &Path, sha256: bool, commit: Option<&ObjectId>) -> io::Result<()> {
    fs::create_dir(place.join("refs"))?;
    fs::create_dir(place.join("info"))?;
    let head = commit.map_or("ref: refs/heads/none", ObjectId::as_str);
    fs::write(place.join("HEAD"), format!("{head}\n"))?;
    let format = if sha256 {
        "\trepositoryFormatVersion = 1\n[extensions]\n\tobjectFormat = sha256\n"
    } else {
        "\trepositoryFormatVersion = 0\n"
    };
    fs::write(
        place.join("config"),
        format!("[core]\n\tbare = true\n{format}"),
    )
}

/// Lets a store see the contents of a repository, which has them in this folder.
pub(super) fn add_contents(store: &Path, objects: &Path) -> io::Result<()> {
    let list = store.join(CONTENTS);
    // In quotes, a path can have any letter.
    let mut line = vec![b'"'];
    for letter in objects.as_os_str().as_bytes() {
        match letter {
            b'\n' => line.extend(b"\\n"),
            b'"' | b'\\' => line.extend([b'\\', *letter]),
            _ => line.push(*letter),
        }
    }
    line.extend(b"\"\n");
    let _alone = STORES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut known = fs::read(&list)?;
    if known
        .split_inclusive(|byte| *byte == b'\n')
        .any(|known| known == line)
    {
        return Ok(());
    }
    known.extend(line);
    // In one step, because half a line would spoil the next one, too.
    let mut new = NamedTempFile::new_in(list.parent().unwrap_or(store))?;
    new.write_all(&known)?;
    new.as_file().sync_all()?;
    new.persist(list)?;
    Ok(())
}

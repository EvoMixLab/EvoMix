//! What a repository must not do when EvoMix looks at it, and what EvoMix must not do to it.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};

use crate::TestResult;
use crate::support::{Lab, copy, pipe, snapshot_of, taken, write};

/// Git itself would wait for somebody who writes into it.
#[tokio::test]
async fn rules_that_are_a_pipe_do_not_count() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(
        &shop,
        &[(".git/info/exclude", "*.log\n"), ("noise.log", "noise")],
    )?;
    let store = lab.store(&shop).await?;
    assert_eq!(taken(&lab, &store).await?.len(), 1);

    fs::remove_file(shop.join(".git/info/exclude"))?;
    let mut writers = Vec::new();
    for name in ["exclude", "attributes", "sparse-checkout"] {
        let place = shop.join(".git/info").join(name);
        pipe(&place)?;
        let mut writer = File::options().read(true).write(true).open(place)?;
        writer.write_all(b"*.log\n")?;
        writers.push(writer);
    }

    assert_eq!(taken(&lab, &store).await?.len(), 2);
    Ok(())
}

/// A copy would fill the disk. Git itself refuses both at once.
#[tokio::test]
async fn an_index_without_an_end_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let index = shop.join(".git/index");
    let store = lab.store(&shop).await?;
    for (is_file, reason) in [(false, " is no file"), (true, ": file too large")] {
        fs::remove_file(&index)?;
        if is_file {
            File::create(&index)?.set_len(1 << 40)?;
        } else {
            symlink("/dev/zero", &index)?;
        }

        let error = snapshot_of(&store).await.err().ok_or("no error")?;

        assert_eq!(error.to_string(), format!("{}{reason}", index.display()));
    }
    Ok(())
}

/// The content of every file in a folder, and the time of its last change.
fn state(folder: &Path, state: &mut BTreeMap<PathBuf, (Vec<u8>, i64, i64)>) -> TestResult {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let about = path.symlink_metadata()?;
        let content = if about.is_dir() {
            self::state(&path, state)?;
            Vec::new()
        } else {
            fs::read(&path)?
        };
        state.insert(path, (content, about.mtime(), about.mtime_nsec()));
    }
    Ok(())
}

/// Git gives a stored content a new time when somebody stores it again, and even a whole pack.
#[tokio::test]
async fn leaves_the_repository_as_it_is() -> TestResult {
    for is_packed in [false, true] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        write(
            &shop,
            &[
                ("empty.txt", ""),
                ("src/main.rs", "one"),
                ("lines.txt", "a\r\nb\r\n"),
            ],
        )?;
        // From 100 on, contents and folders are stored in another way.
        for number in 0..100 {
            let path = format!("many/{number}/file.txt");
            write(&shop, &[(&path, &number.to_string())])?;
        }
        lab.commit(&shop)?;
        write(&shop, &[("empty.txt", "full"), ("src/main.rs", "two")])?;
        lab.commit(&shop)?;
        write(&shop, &[("src/main.rs", "put aside")])?;
        lab.git(&shop, &["stash", "--quiet"])?;
        if is_packed {
            lab.git(&shop, &["repack", "--quiet", "-a", "-d"])?;
        }
        write(&shop, &[("staged.txt", "staged")])?;
        lab.git(&shop, &["add", "staged.txt"])?;
        let mut before = BTreeMap::new();
        state(&shop.join(".git"), &mut before)?;
        let store = lab.store(&shop).await?;

        // All of these contents and folders are in the repository already.
        write(
            &shop,
            &[
                ("empty.txt", ""),
                ("src/main.rs", "one"),
                ("also empty.txt", ""),
            ],
        )?;
        write(&shop, &[("lines.txt", "a\r\nb\r\nc\r\n")])?;
        copy(&shop.join("many"), &shop.join("again"))?;
        taken(&lab, &store).await?;
        fs::remove_file(shop.join("also empty.txt"))?;
        write(
            &shop,
            &[
                ("empty.txt", "full"),
                ("src/main.rs", "two"),
                ("lines.txt", "a\r\nb\r\n"),
            ],
        )?;
        taken(&lab, &store).await?;

        let mut after = BTreeMap::new();
        state(&shop.join(".git"), &mut after)?;
        for (path, what) in &before {
            let changed = after.get(path) != Some(what);
            assert!(!changed, "{path:?} has changed, packed: {is_packed}");
        }
        assert_eq!(before.len(), after.len());
    }
    Ok(())
}

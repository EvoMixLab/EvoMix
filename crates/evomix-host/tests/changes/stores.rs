//! Where the contents are kept, and what becomes of them over time.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use evomix_host::changes::{FolderStore, Root, repository_in};

use crate::TestResult;
use crate::support::{Lab, copy, expected, files, fill, snapshot_of, taken, write};

/// The folder of the only store.
fn only_store(lab: &Lab) -> TestResult<PathBuf> {
    match &lab.stores()?[..] {
        [store] => Ok(store.clone()),
        stores => Err(format!("{} stores", stores.len()).into()),
    }
}

/// Sessions can work in the same folder, and each opens the store for itself.
#[tokio::test]
async fn sessions_share_a_store() -> TestResult {
    let lab = Lab::new()?;
    for number in 1..=10 {
        let shop = lab.repository(&format!("shop {number}"))?;
        write(&shop, &[("new.txt", "new")])?;
        let open = || lab.store(&shop);
        let (one, other, ..) = tokio::join!(open(), open(), open(), open());
        assert_eq!(lab.stores()?.len(), number);

        let (one, other) = (one?, other?);
        let (one, other) = tokio::join!(snapshot_of(&one), snapshot_of(&other));

        assert_eq!(one?, other?);
    }
    Ok(())
}

/// Nothing of the last snapshot is in memory then.
#[tokio::test]
async fn a_store_survives_a_restart() -> TestResult {
    let mut lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("file.txt", "two\n"), ("new.txt", "new")])?;
    let store = lab.store(&shop).await?;
    let before = snapshot_of(&store).await?.tree;
    drop(store);
    // A store in another place is one that this process has never used.
    let data = lab.place.join("data of the next start");
    fs::rename(&lab.data, &data)?;
    lab.data = data;

    let store = lab.store(&shop).await?;

    let all = expected(&[("file.txt", "two\n"), ("new.txt", "new")]);
    assert_eq!(files(&lab, &store, &before).await?, all);
    assert_eq!(snapshot_of(&store).await?.tree, before);
    assert_eq!(fs::read_dir(only_store(&lab)?.join("roots"))?.count(), 1);
    Ok(())
}

/// A repository can lose its contents, also while an agent works. The store has never had those of its files,
/// but it still knows all names.
#[tokio::test]
async fn a_snapshot_keeps_its_folders() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("folder/inner/file.txt", "text")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let first = snapshot_of(&store).await?.tree;
    write(&shop, &[("other/file.txt", "text")])?;
    lab.commit(&shop)?;
    let second = snapshot_of(&store).await?.tree;

    fs::remove_dir_all(shop.join(".git"))?;

    assert_eq!(lab.entries(&first)?.len(), 2);
    assert_eq!(lab.entries(&second)?.len(), 3);
    Ok(())
}

/// Otherwise a power cut could leave empty files. Git takes them for contents that it has, and would never
/// write them again.
#[tokio::test]
async fn git_waits_until_the_disk_has_everything() -> TestResult {
    let lab = Lab::new()?;
    if !lab.git_has_batches()? {
        return Ok(());
    }
    let shop = lab.repository("shop")?;
    for number in 0..100 {
        write(
            &shop,
            &[(&format!("{number}/file.txt"), &number.to_string())],
        )?;
    }
    lab.commit(&shop)?;
    // Many contents come in one pack, and so do the 100 folders of the last commit.
    for (number, command, count) in [
        (1, "update-index", 1),
        (2, "update-index", 150),
        (3, "write-tree", 1),
        (4, "pack-objects", 1),
    ] {
        let report = lab.place.join(number.to_string());
        let script = format!(r#"export GIT_TRACE2_EVENT="{}""#, report.display());
        let git = lab.git_with(command, &script).await?;
        // Each folder has a store of its own, which is still empty.
        let folder = lab.place.join(format!("shop {number}"));
        copy(&shop, &folder)?;
        let store = lab.store_with(&folder, git).await?;
        fill(&folder.join("new"), count, command)?;

        snapshot_of(&store).await?;

        let report = fs::read_to_string(report)?;
        assert!(report.contains("hardware-flush"), "{number}: {report}");
    }
    Ok(())
}

/// The program that the last snapshot has used is not there any more, for example after an update.
#[tokio::test]
async fn a_git_that_has_moved_does_no_harm() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let old = lab.git_with("never", "").await?;
    let store = lab.store_with(&shop, old.clone()).await?;
    let before = snapshot_of(&store).await?;
    fs::remove_file(old.path())?;

    let store = lab.store(&shop).await?;

    assert_eq!(snapshot_of(&store).await?, before);
    Ok(())
}

/// macOS puts a file into every folder that somebody opens in the Finder.
#[tokio::test]
async fn files_of_the_finder_do_no_harm() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let store = lab.store(&shop).await?;
    let (folders, place) = (lab.data.join("changes/folders"), only_store(&lab)?);
    for folder in [&folders, &place, &place.join("roots"), &place.join("taken")] {
        fs::write(folder.join(".DS_Store"), "")?;
    }

    let before = snapshot_of(&store).await?;

    assert_eq!(snapshot_of(&lab.store(&shop).await?).await?, before);
    Ok(())
}

#[tokio::test]
async fn a_failed_snapshot_leaves_nothing_behind() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let failing = lab.git_with("status", "echo no luck >&2; exit 1").await?;
    let store = lab.store_with(&shop, failing).await?;
    for _ in 0..3 {
        let error = snapshot_of(&store).await.err().ok_or("no error")?;
        assert_eq!(error.to_string(), "git status failed: no luck");
        let roots = only_store(&lab)?.join("roots");
        assert_eq!(fs::read_dir(roots)?.count(), 1);
    }
    Ok(())
}

/// Git leaves them when it is ended in the middle of its work, and never looks at them again.
#[tokio::test]
async fn unfinished_contents_go() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("new.txt", "new")])?;
    let store = lab.store(&shop).await?;
    let before = snapshot_of(&store).await?;
    let place = only_store(&lab)?;
    let unfinished = [
        "taken/tmp_objdir-bulk-fsync-a/12/3456",
        "taken/pack/tmp_pack_b",
        "taken/56/tmp_obj_c",
        "objects/pack/tmp_pack_d",
    ];
    write(&place, &unfinished.map(|path| (path, "half")))?;
    let failing = lab.git_with("status", "exit 1").await?;
    let failing = lab.store_with(&shop, failing).await?;
    assert!(snapshot_of(&failing).await.is_err());

    assert_eq!(snapshot_of(&store).await?, before);

    for path in unfinished {
        let first = path.split('/').take(2).collect::<Vec<_>>().join("/");
        let is_folder = !first.contains("tmp_");
        assert_eq!(place.join(&first).exists(), is_folder, "{first}");
        assert!(!place.join(path).exists(), "{path}");
    }
    Ok(())
}

/// Only the person may look into the copies.
#[tokio::test]
async fn nobody_else_sees_the_contents() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    lab.store(&shop).await?;
    for folder in [lab.data.join("changes"), only_store(&lab)?] {
        let mode = fs::metadata(&folder)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{folder:?}");
    }
    Ok(())
}

/// In another store, Git takes attributes from stored files too, and one line could hide a change.
#[tokio::test]
async fn a_store_is_bare() -> TestResult {
    let lab = Lab::new()?;
    let (shop, cafe) = (lab.repository("shop")?, lab.place.join("cafe"));
    lab.git(
        &lab.place,
        &["init", "--quiet", "--object-format=sha256", "cafe"],
    )?;
    lab.store(&shop).await?;
    lab.store(&cafe).await?;

    let stores = lab.stores()?;

    assert_eq!(stores.len(), 2);
    for store in stores {
        let option = format!("--git-dir={}", store.display());
        let question = [&option, "rev-parse", "--is-bare-repository"];
        assert_eq!(lab.git(&lab.place, &question)?, "true");
    }
    Ok(())
}

#[tokio::test]
async fn a_folder_that_has_gone_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let notes = lab.place.join("notes");
    write(&notes, &[("one.txt", "one")])?;
    let store = lab.store(&notes).await?;
    taken(&lab, &store).await?;

    fs::rename(&notes, lab.place.join("moved"))?;
    assert!(snapshot_of(&store).await.is_err());

    fs::rename(lab.place.join("moved"), &notes)?;
    assert_eq!(taken(&lab, &store).await?, expected(&[("one.txt", "one")]));
    // Somebody deletes the store while a session still has it.
    fs::remove_dir_all(lab.data.join("changes"))?;
    assert!(snapshot_of(&store).await.is_err());
    let git = lab.found_git(None).await?;
    let root = Root {
        folder: notes.clone(),
        git: repository_in(&notes).await?,
    };
    let store = FolderStore::open(&lab.data, root, git).await?;
    assert_eq!(taken(&lab, &store).await?, expected(&[("one.txt", "one")]));
    Ok(())
}

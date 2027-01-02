//! How much work a snapshot is for Git and for the disk.

use std::fs;
use std::path::Path;

use crate::TestResult;
use crate::support::{Lab, fill, program, snapshot_of, taken, write};

/// How often Git has been started since the last time.
fn started(list: &Path) -> TestResult<usize> {
    let commands = fs::read_to_string(list)?;
    fs::write(list, "")?;
    Ok(commands.lines().count())
}

#[tokio::test]
async fn an_unchanged_folder_needs_three_commands() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("new.txt", "new"), ("folder/file.txt", "text")])?;
    lab.commit(&shop)?;
    let (git, list) = (lab.found_git(None).await?, lab.place.join("commands"));
    let script = format!(
        r#"echo "$*" >> "{}"; exec "{}" "$@""#,
        list.display(),
        git.path().display()
    );
    let counting = program(&lab.place.join("counting"), "git", &script)?;
    let counting = lab.found_git(counting.parent()).await?;
    let store = lab.store_with(&shop, counting).await?;
    snapshot_of(&store).await?;
    started(&list)?;

    snapshot_of(&store).await?;

    assert_eq!(started(&list)?, 3);
    Ok(())
}

/// With 100,000 files, a list of all of them takes as long as looking for changes.
#[tokio::test]
async fn git_lists_only_what_differs() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    fill(&shop, 100, "the shop")?;
    lab.commit(&shop)?;
    let (git, printed) = (lab.found_git(None).await?, lab.place.join("printed"));
    let script = format!(
        r#""{}" "$@" >> "{}""#,
        git.path().display(),
        printed.display()
    );
    let git = lab.git_with("status", &script).await?;
    let store = lab.store_with(&shop, git).await?;

    taken(&lab, &store).await?;
    assert_eq!(fs::read(&printed)?.len(), 0);

    write(&shop, &[("file.txt", "two\n")])?;
    assert_eq!(taken(&lab, &store).await?["file.txt"], "two\n");
    let printed = String::from_utf8(fs::read(&printed)?)?;
    assert_eq!(printed.split_terminator('\0').count(), 1, "{printed:?}");
    Ok(())
}

/// The files with a content or a folder of their own in this store, and the packs.
fn stored(store: &Path) -> TestResult<(usize, usize)> {
    let (mut files, mut packs) = (0, 0);
    for folder in fs::read_dir(store.join("taken"))? {
        for file in fs::read_dir(folder?.path())? {
            let name = file?.file_name();
            let name = name.to_string_lossy();
            files += usize::from(!name.contains('.'));
            packs += usize::from(name.ends_with(".pack"));
        }
    }
    Ok((files, packs))
}

/// Git would write each of them into a file of its own, and there can be thousands.
#[tokio::test]
async fn new_files_come_in_one_pack() -> TestResult {
    // The 8 folders, the one around them, and what is different in the store because of the attributes.
    for (attributes, files) in [("*.none text\n", 9), ("* text=auto\n", 10)] {
        let lab = Lab::new()?;
        if !lab.git_has_batches()? {
            return Ok(());
        }
        let shop = lab.repository("shop")?;
        let lines = ("lines.txt", "one\r\ntwo\r\n");
        write(&shop, &[(".gitattributes", attributes), lines])?;
        fill(&shop, 150, "the shop")?;
        let store = lab.store(&shop).await?;

        let tree = snapshot_of(&store).await?.tree;

        assert_eq!(tree.as_str(), lab.tree_of_git(&shop)?, "{attributes}");
        let [place] = &lab.stores()?[..] else {
            return Err("one store".into());
        };
        assert_eq!(stored(place)?, (files, 1), "{attributes}");
    }
    Ok(())
}

#[tokio::test]
async fn unchanged_folders_come_in_one_pack() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    fill(&shop, 2100, "the shop")?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    snapshot_of(&store).await?;
    let [place] = &lab.stores()?[..] else {
        return Err("one store".into());
    };
    // The folder around all others is the only one with a file of its own.
    assert_eq!(stored(place)?, (1, 1));

    // The content, its folder, and the one around it.
    write(&shop, &[("7/140.txt", "changed")])?;
    let changed = snapshot_of(&store).await?.tree;
    assert_eq!(changed.as_str(), lab.tree_of_git(&shop)?);
    assert_eq!(stored(place)?, (4, 1));
    Ok(())
}

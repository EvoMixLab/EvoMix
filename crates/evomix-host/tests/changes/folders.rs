//! Every kind of folder in which an agent can work.

use std::fs;

use crate::TestResult;
use crate::support::{Lab, expected, files, snapshot_of, taken, write};

#[tokio::test]
async fn a_repository_without_a_commit() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.place.join("shop");
    fs::create_dir(&shop)?;
    lab.git(&shop, &["init", "--quiet"])?;
    let store = lab.store(&shop).await?;
    assert_eq!(taken(&lab, &store).await?, expected(&[]));

    write(&shop, &[("one.txt", "one"), ("two/two.txt", "two")])?;
    write(&shop, &[(".gitignore", "*.log\n"), ("noise.log", "noise")])?;
    lab.git(&shop, &["add", "one.txt"])?;

    let snapshot = snapshot_of(&store).await?;
    assert_eq!(snapshot.tree.as_str(), lab.tree_of_git(&shop)?);
    assert_eq!(snapshot.gaps, []);
    Ok(())
}

#[tokio::test]
async fn no_repository() -> TestResult {
    let lab = Lab::new()?;
    let notes = lab.place.join("notes");
    write(&notes, &[("one.txt", "one"), ("more/two.txt", "two")])?;
    write(
        &notes,
        &[("more/.gitignore", "*.log\n"), ("more/noise.log", "noise")],
    )?;
    let store = lab.store(&notes).await?;
    let all = [
        ("one.txt", "one"),
        ("more/two.txt", "two"),
        ("more/.gitignore", "*.log\n"),
    ];
    assert_eq!(taken(&lab, &store).await?, expected(&all));

    fs::remove_file(notes.join("one.txt"))?;
    write(&notes, &[("more/two.txt", "three")])?;

    let all = [("more/two.txt", "three"), ("more/.gitignore", "*.log\n")];
    assert_eq!(taken(&lab, &store).await?, expected(&all));
    assert!(!notes.join(".git").exists());
    Ok(())
}

/// Rules that are not in the folder are those of the repository that it belongs to.
#[tokio::test]
async fn a_linked_worktree() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[(".git/info/exclude", "*.log\n")])?;
    write(&shop, &[(".git/info/attributes", "*.txt text\n")])?;
    let linked = lab.place.join("linked");
    let arguments = ["worktree", "add", "--quiet", "-b", "other"];
    let path = linked.to_str().ok_or("no text")?;
    lab.git(&shop, &[&arguments[..], &[path]].concat())?;
    write(&shop, &[("file.txt", "not here")])?;
    write(&linked, &[("new.txt", "a\r\n"), ("noise.log", "noise")])?;
    // Git does not read these.
    let own = [
        ("info/exclude", "*.txt\n"),
        ("info/attributes", "*.txt -text\n"),
    ];
    write(&shop.join(".git/worktrees/linked"), &own)?;
    let store = lab.store(&linked).await?;

    let found = taken(&lab, &store).await?;

    assert_eq!(
        found,
        expected(&[("file.txt", "one\n"), ("new.txt", "a\n")])
    );
    Ok(())
}

#[tokio::test]
async fn sha256() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.place.join("shop");
    fs::create_dir(&shop)?;
    lab.git(&shop, &["init", "--quiet", "--object-format=sha256"])?;
    write(&shop, &[("file.txt", "one"), ("gone.txt", "gone")])?;
    lab.commit(&shop)?;
    fs::remove_file(shop.join("gone.txt"))?;
    write(&shop, &[("new.txt", "new")])?;
    let store = lab.store(&shop).await?;

    let found = taken(&lab, &store).await?;

    let all = [("file.txt", "one"), ("new.txt", "new")];
    assert_eq!(found, expected(&all));
    // The same folder without a repository, and then with another kind of one.
    fs::remove_dir_all(shop.join(".git"))?;
    assert_eq!(taken(&lab, &store).await?, expected(&all));
    lab.git(&shop, &["init", "--quiet"])?;
    assert!(snapshot_of(&store).await.is_err());
    let store = lab.store(&shop).await?;
    assert_eq!(taken(&lab, &store).await?, expected(&all));
    Ok(())
}

#[tokio::test]
async fn a_repository_that_begins_later() -> TestResult {
    let lab = Lab::new()?;
    let notes = lab.place.join("notes");
    write(&notes, &[("one.txt", "one"), ("more/two.txt", "two")])?;
    let store = lab.store(&notes).await?;
    let before = snapshot_of(&store).await?;

    lab.git(&notes, &["init", "--quiet"])?;
    assert_eq!(snapshot_of(&store).await?, before);
    lab.commit(&notes)?;
    assert_eq!(snapshot_of(&store).await?, before);

    // And ends again.
    fs::remove_dir_all(notes.join(".git"))?;
    assert_eq!(snapshot_of(&store).await?, before);
    Ok(())
}

/// A list of folders has colons between them, and some letters stand for others in it.
#[tokio::test]
async fn a_colon_in_the_path() -> TestResult {
    let lab = Lab::new()?;
    for name in ["a:b", "\"a\\b\"", "a\nb", "#a", " a", "ä"] {
        let shop = lab.repository(name)?;
        write(&shop, &[("known.txt", "known")])?;
        lab.commit(&shop)?;
        write(&shop, &[("new.txt", "new")])?;
        let store = lab.store(&shop).await?;

        let snapshot = snapshot_of(&store).await?;

        let all = [
            ("file.txt", "one\n"),
            ("known.txt", "known"),
            ("new.txt", "new"),
        ];
        let found = files(&lab, &store, &snapshot.tree).await?;
        assert_eq!(found, expected(&all), "{name:?}");
    }
    Ok(())
}

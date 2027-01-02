//! What a snapshot holds.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::time::Duration;

use crate::TestResult;
use crate::support::{Lab, NAMES, allow, expected, files, pipe, snapshot_of, taken, write};

#[tokio::test]
async fn holds_what_git_would_commit() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    for name in NAMES {
        write(
            &shop,
            &[
                (&format!("old/{name}"), name),
                (&format!("stays/{name}"), name),
            ],
        )?;
        write(
            &shop,
            &[
                (&format!("goes/{name}"), name),
                (&format!("moves/{name}"), name),
            ],
        )?;
    }
    write(
        &shop,
        &[("lines.txt", "one\r\ntwo\r\n"), ("run.sh", "#!/bin/sh\n")],
    )?;
    fs::write(shop.join("latin.txt"), b"caf\xe9\n")?;
    fs::write(shop.join("picture.bin"), [0, 1, 2, 255].repeat(100))?;
    symlink("file.txt", shop.join("link"))?;
    write(&shop, &[(".gitignore", "*.log\n"), ("noise.log", "noise")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let first = snapshot_of(&store).await?;
    assert_eq!(first.tree.as_str(), lab.tree_of_git(&shop)?);

    for name in NAMES {
        write(
            &shop,
            &[
                (&format!("old/{name}"), "changed\n"),
                (&format!("new/{name}"), name),
            ],
        )?;
        fs::remove_file(shop.join("goes").join(name))?;
    }
    fs::rename(shop.join("moves"), shop.join("moved"))?;
    write(
        &shop,
        &[("lines.txt", "one\r\nthree\r\n"), ("more.txt", "four\r\n")],
    )?;
    fs::write(shop.join("latin.txt"), b"th\xe9\n")?;
    fs::write(shop.join("picture.bin"), [0, 3, 2, 255].repeat(100))?;
    allow(&shop.join("run.sh"), 0o755)?;
    fs::remove_file(shop.join("link"))?;
    symlink("run.sh", shop.join("link"))?;

    let second = snapshot_of(&store).await?;

    assert_eq!(second.tree.as_str(), lab.tree_of_git(&shop)?);
    assert_eq!(second.gaps, []);
    assert_ne!(first.tree, second.tree);
    Ok(())
}

/// Whether something is staged, committed or in the middle of a merge makes no difference.
#[tokio::test]
async fn follows_the_files_and_not_the_index() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[(".gitignore", "*.log\n"), ("gone.txt", "gone\n")])?;
    lab.commit(&shop)?;
    lab.git(&shop, &["branch", "other"])?;
    let store = lab.store(&shop).await?;
    write(&shop, &[("file.txt", "two\n"), ("new.txt", "new\n")])?;
    fs::remove_file(shop.join("gone.txt"))?;
    let before = snapshot_of(&store).await?.tree;
    assert_eq!(before.as_str(), lab.tree_of_git(&shop)?);

    for command in [
        &["add", "--intent-to-add", "new.txt"][..],
        &["add", "--all"],
        &["commit", "--quiet", "--message", "two"],
        &["reset", "--quiet", "--soft", "HEAD~1"],
        &["reset", "--quiet"],
        &["rm", "--quiet", "--cached", "file.txt"],
    ] {
        lab.git(&shop, command)?;
        assert_eq!(snapshot_of(&store).await?.tree, before, "{command:?}");
    }

    // A file that Git ignores and has been told to know.
    write(&shop, &[("forced.log", "one")])?;
    assert_eq!(snapshot_of(&store).await?.tree, before);
    lab.git(&shop, &["add", "--force", "forced.log"])?;
    write(&shop, &[("forced.log", "two")])?;
    let forced = files(&lab, &store, &snapshot_of(&store).await?.tree).await?;
    assert_eq!(forced["forced.log"], "two");

    lab.commit(&shop)?;
    lab.git(&shop, &["switch", "--quiet", "other"])?;
    let switched = snapshot_of(&store).await?.tree;
    assert_eq!(switched.as_str(), lab.tree_of_git(&shop)?);
    write(&shop, &[("file.txt", "three\n")])?;
    lab.commit(&shop)?;
    assert!(lab.git(&shop, &["merge", "--quiet", "main"]).is_err());
    assert!(fs::read_to_string(shop.join("file.txt"))?.contains("<<<<<<<"));
    let merging = snapshot_of(&store).await?.tree;
    assert_eq!(merging.as_str(), lab.tree_of_git(&shop)?);
    fs::remove_file(shop.join("file.txt"))?;
    let merging = snapshot_of(&store).await?.tree;
    assert_eq!(merging.as_str(), lab.tree_of_git(&shop)?);
    Ok(())
}

/// Git compares whole seconds and the size, so it has to read a file again that has changed just now.
#[tokio::test]
async fn a_change_within_the_same_second_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let store = lab.store(&shop).await?;
    let mut trees = HashSet::new();
    for round in 0..200 {
        write(&shop, &[("file.txt", &format!("{round:03}"))])?;

        let tree = snapshot_of(&store).await?.tree;

        assert!(trees.insert(tree), "{round} looks as one before");
    }
    assert_eq!(taken(&lab, &store).await?, expected(&[("file.txt", "199")]));
    Ok(())
}

/// The file has the size and the time that the repository's index has for it. Only the time of this index shows
/// that Git has to read the file again, so the copy needs that time.
#[tokio::test]
async fn a_change_right_after_a_commit_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let second = |path: &str| -> TestResult<i64> { Ok(fs::metadata(shop.join(path))?.mtime()) };
    loop {
        write(&shop, &[("file.txt", "old")])?;
        lab.git(
            &shop,
            &[
                "commit",
                "--quiet",
                "--all",
                "--message",
                "old",
                "--allow-empty",
            ],
        )?;
        let first = second("file.txt")?;
        write(&shop, &[("file.txt", "new")])?;
        if first == second("file.txt")? && first == second(".git/index")? {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(1100)).await;

    let store = lab.store(&shop).await?;

    assert_eq!(taken(&lab, &store).await?, expected(&[("file.txt", "new")]));
    Ok(())
}

#[tokio::test]
async fn a_file_becomes_a_folder() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(
        &shop,
        &[
            ("thing", "a file"),
            ("folder/inner", "inner"),
            ("other/inner", "other"),
        ],
    )?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    let before = taken(&lab, &store).await?;

    fs::remove_file(shop.join("thing"))?;
    write(&shop, &[("thing/one", "one"), ("thing/two/three", "three")])?;
    fs::remove_dir_all(shop.join("folder"))?;
    symlink("other", shop.join("folder"))?;
    assert_eq!(
        taken(&lab, &store).await?,
        expected(&[
            ("file.txt", "one\n"),
            ("thing/one", "one"),
            ("thing/two/three", "three"),
            ("folder", "-> other"),
            ("other/inner", "other"),
        ])
    );

    fs::remove_dir_all(shop.join("thing"))?;
    fs::remove_file(shop.join("folder"))?;
    write(&shop, &[("thing", "a file"), ("folder/inner", "inner")])?;
    assert_eq!(taken(&lab, &store).await?, before);
    Ok(())
}

/// A disk that ignores capitals can spell a folder in another way than Git, which goes on with its own name.
#[tokio::test]
async fn a_new_file_goes_into_the_folder_that_git_knows() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(
        &shop,
        &[("Parts/Inner/one.txt", "one"), ("Parts/two.txt", "two")],
    )?;
    lab.commit(&shop)?;
    lab.git(&shop, &["config", "core.ignoreCase", "true"])?;
    // Otherwise somebody has copied the repository to a disk on which these are other folders.
    let is_same = shop.join("parts").exists();
    if is_same {
        fs::rename(shop.join("Parts"), shop.join("parts"))?;
        fs::rename(shop.join("parts/Inner"), shop.join("parts/inner"))?;
    }
    write(
        &shop,
        &[
            ("parts/inner/three.txt", "three"),
            ("parts/four.txt", "four"),
            ("parts/Other/five.txt", "five"),
        ],
    )?;
    let store = lab.store(&shop).await?;

    let tree = snapshot_of(&store).await?.tree;

    let (inner, parts) = match is_same {
        true => ("Parts/Inner", "Parts"),
        false => ("parts/inner", "parts"),
    };
    let all = [
        "file.txt".to_owned(),
        "Parts/Inner/one.txt".to_owned(),
        "Parts/two.txt".to_owned(),
        format!("{inner}/three.txt"),
        format!("{parts}/four.txt"),
        format!("{parts}/Other/five.txt"),
    ];
    let names: BTreeSet<_> = lab.entries(&tree)?.into_keys().collect();
    assert_eq!(names, BTreeSet::from(all));
    if is_same {
        assert_eq!(tree.as_str(), lab.tree_of_git(&shop)?);
    }
    Ok(())
}

/// Git knows nothing of a folder any more when all its files have gone.
#[tokio::test]
async fn a_folder_with_only_new_files_has_its_new_name() -> TestResult {
    let lab = Lab::new()?;
    for (shop, old, new) in [
        ("one", "src/Parts/one.txt", "src/parts/two.txt"),
        ("two", "Tests/one.txt", "tests/two.txt"),
    ] {
        let shop = lab.repository(shop)?;
        write(&shop, &[(old, "one")])?;
        lab.commit(&shop)?;
        let store = lab.store(&shop).await?;
        snapshot_of(&store).await?;
        let folder = shop.join(old);
        fs::remove_dir_all(folder.parent().ok_or("no folder")?)?;
        write(&shop, &[(new, "two")])?;

        let changed = snapshot_of(&store).await?.tree;

        assert_eq!(changed.as_str(), lab.tree_of_git(&shop)?, "{new}");
        lab.commit(&shop)?;
        assert_eq!(snapshot_of(&store).await?.tree, changed, "{new}");
    }
    Ok(())
}

/// A name can change only in its capitals, or in how an accent or a letter such as `ß` is written. On many disks,
/// the old name still leads to the file then, and Git takes the new one for another file. With the setting of such a
/// disk on one that is different, Git says nothing of the new name. And if Git has to put accents together, each
/// name that the index has in another way is new to it.
#[tokio::test]
async fn every_file_has_one_name() -> TestResult {
    for (ignores_capitals, composes) in [("true", "false"), ("false", "true")] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        lab.git(&shop, &["config", "core.precomposeUnicode", "false"])?;
        write(&shop, &[("Docs/a.txt", "a"), ("Übungen/b.txt", "b")])?;
        write(&shop, &[("übersicht.md", "c"), ("gr\u{fc}n.txt", "d")])?;
        write(&shop, &[("Straße.md", "f"), ("one;two.md", "g")])?;
        write(&shop, &[("ru\u{308}ben.txt", "h"), ("öl.md", "i")])?;
        fs::hard_link(shop.join("öl.md"), shop.join("also oil.md"))?;
        lab.commit(&shop)?;
        lab.git(&shop, &["config", "core.ignoreCase", ignores_capitals])?;
        lab.git(&shop, &["config", "core.precomposeUnicode", composes])?;
        write(&shop, &[("über.txt", "e")])?;
        let store = lab.store(&shop).await?;
        taken(&lab, &store).await?;
        for (old, new) in [
            ("file.txt", "File.txt"),
            ("Docs", "docs"),
            ("Übungen", "übungen"),
            ("übersicht.md", "Übersicht.md"),
            ("gr\u{fc}n.txt", "gru\u{308}n.txt"),
            ("Straße.md", "STRASSE.md"),
            // Another sign that looks the same, for Greek.
            ("one;two.md", "one\u{37e}two.md"),
            ("öl.md", "Öl.md"),
            ("über.txt", "Über.txt"),
        ] {
            fs::rename(shop.join(old), shop.join(new))?;
        }

        let found = taken(&lab, &store).await?;

        let mut texts: Vec<&str> = found.values().map(String::as_str).collect();
        texts.sort_unstable();
        let all = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "i", "one\n"];
        assert_eq!(texts, all, "{found:?}");
        assert_eq!(taken(&lab, &store).await?, found);
    }
    Ok(())
}

/// The disk can write each of both in another way than Git.
#[tokio::test]
async fn two_names_for_one_file_can_be_two_files() -> TestResult {
    for (known, now, new) in [
        ("für alle.txt", "für alle.txt", "für mich.txt"),
        ("README.md", "Readme.md", "copy.md"),
        ("u\u{308}ber.txt", "u\u{308}ber.txt", "copy.txt"),
        ("one.txt", "one.txt", "u\u{308}ber.txt"),
        ("one.txt", "one.txt", "One.txt"),
    ] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        write(&shop, &[(known, "text")])?;
        lab.commit(&shop)?;
        let store = lab.store(&shop).await?;
        fs::rename(shop.join(known), shop.join(now))?;
        if shop.join(new).exists() {
            continue;
        }
        fs::hard_link(shop.join(now), shop.join(new))?;

        let found = snapshot_of(&store).await?.tree;

        assert_eq!(found.as_str(), lab.tree_of_git(&shop)?, "{now} and {new}");
        assert_eq!(lab.entries(&found)?.len(), 3, "{now} and {new}");
    }
    Ok(())
}

/// Git would take the new name for one more file.
#[tokio::test]
async fn a_file_can_get_a_second_name_together_with_new_capitals() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("öl.md", "text")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    fs::rename(shop.join("öl.md"), shop.join("Öl.md"))?;
    for second in ["also oil.md", "ω.md"] {
        fs::hard_link(shop.join("Öl.md"), shop.join(second))?;
    }

    let found = taken(&lab, &store).await?;

    let is_same = shop.join("öl.md").exists();
    let name = if is_same { "öl.md" } else { "Öl.md" };
    let all = [
        ("file.txt", "one\n"),
        (name, "text"),
        ("also oil.md", "text"),
        ("ω.md", "text"),
    ];
    assert_eq!(found, expected(&all));
    Ok(())
}

/// The old name of a file can lead to it over a link, and Git keeps that name if the mark of a sparse checkout says
/// that the file is not there.
#[tokio::test]
async fn a_link_to_a_folder_that_has_moved_hides_no_file() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("für/uns/alle.txt", "text")])?;
    lab.commit(&shop)?;
    let marks = ["update-index", "--skip-worktree", "für/uns/alle.txt"];
    lab.git(&shop, &marks)?;
    fs::rename(shop.join("für"), shop.join("büro"))?;
    symlink("büro", shop.join("für"))?;
    let store = lab.store(&shop).await?;

    let found = taken(&lab, &store).await?;

    let all = [
        ("file.txt", "one\n"),
        ("büro/uns/alle.txt", "text"),
        ("für", "-> büro"),
    ];
    assert_eq!(found, expected(&all));
    Ok(())
}

/// Git still reads the attributes of a file that has gone, as long as its index has that file.
#[tokio::test]
async fn rules_count_as_they_are_now() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[(".gitattributes", "*.txt text")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    write(&shop, &[("one.txt", "a\r\n")])?;
    assert_eq!(taken(&lab, &store).await?["one.txt"], "a\n");

    fs::remove_file(shop.join(".gitattributes"))?;
    write(&shop, &[("two.txt", "a\r\n")])?;
    assert_eq!(taken(&lab, &store).await?["two.txt"], "a\r\n");

    lab.git(&shop, &["config", "core.autocrlf", "input"])?;
    write(&shop, &[("three.txt", "a\r\n")])?;
    assert_eq!(taken(&lab, &store).await?["three.txt"], "a\n");
    Ok(())
}

#[tokio::test]
async fn what_is_no_file_counts_as_missing() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("known", "known"), ("other", "one")])?;
    lab.commit(&shop)?;
    let store = lab.store(&shop).await?;
    taken(&lab, &store).await?;

    fs::remove_file(shop.join("known"))?;
    pipe(&shop.join("known"))?;
    pipe(&shop.join("new"))?;
    write(&shop, &[("other", "two")])?;

    let found = taken(&lab, &store).await?;
    assert_eq!(found, expected(&[("file.txt", "one\n"), ("other", "two")]));
    Ok(())
}

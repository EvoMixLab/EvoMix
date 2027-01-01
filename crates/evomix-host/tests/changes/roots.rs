use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use evomix_host::changes::{Around, GitFolder, Root, repository_in, root_around};
use tokio::time::timeout;

use crate::TestResult;
use crate::support::Lab;

/// A repository that keeps everything in this folder.
fn whole(folder: &Path) -> Option<GitFolder> {
    Some(GitFolder {
        own: folder.to_owned(),
        common: folder.to_owned(),
    })
}

const CLOSED: &str = "Permission denied (os error 13)";

fn root(folder: &Path, git: Option<GitFolder>) -> Around {
    let folder = folder.to_owned();
    Around::Root(Root { folder, git })
}

#[tokio::test]
async fn a_repository_and_every_folder_in_it_have_the_same_root() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let inner = shop.join("src/cart");
    fs::create_dir_all(&inner)?;
    let link = lab.place.join("link");
    symlink(&inner, &link)?;

    for folder in [&shop, &inner, &link] {
        let found = root_around(folder, &lab.home).await?;
        assert_eq!(found, root(&shop, whole(&shop.join(".git"))));
    }
    assert_eq!(repository_in(&inner).await?, None);
    Ok(())
}

#[tokio::test]
async fn a_linked_worktree_is_a_root_of_its_own() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    lab.git(&shop, &["worktree", "add", "--quiet", "../fix"])?;
    let fix = lab.place.join("fix");

    let git = GitFolder {
        own: shop.join(".git/worktrees/fix"),
        common: shop.join(".git"),
    };
    assert_eq!(repository_in(&fix).await?, Some(git.clone()));
    assert_eq!(root_around(&fix, &lab.home).await?, root(&fix, Some(git)));
    Ok(())
}

#[tokio::test]
async fn a_submodule_is_a_root_of_its_own() -> TestResult {
    let lab = Lab::new()?;
    lab.repository("library")?;
    let shop = lab.repository("shop")?;
    lab.git(&shop, &["submodule", "--quiet", "add", "../library", "lib"])?;
    let inner = shop.join("lib/src");
    fs::create_dir(&inner)?;

    let found = root_around(&inner, &lab.home).await?;

    let git = whole(&shop.join(".git/modules/lib"));
    assert_eq!(found, root(&shop.join("lib"), git));
    Ok(())
}

#[tokio::test]
async fn a_folder_without_a_repository_is_looked_at_by_itself() -> TestResult {
    let lab = Lab::new()?;
    let notes = lab.place.join("notes");
    fs::create_dir(&notes)?;

    assert_eq!(root_around(&notes, &lab.home).await?, root(&notes, None));

    let missing = root_around(&notes.join("gone"), &lab.home).await;
    assert_eq!(
        missing.err().map(|error| error.kind()),
        Some(ErrorKind::NotFound)
    );
    Ok(())
}

/// Some people keep the settings in their home folder in a repository.
#[tokio::test]
async fn a_repository_of_the_home_folder_does_not_count() -> TestResult {
    let lab = Lab::new()?;
    lab.repository("people/me")?;
    lab.repository("people")?;
    let notes = lab.home.join("notes");
    fs::create_dir(&notes)?;

    assert_eq!(root_around(&notes, &lab.home).await?, root(&notes, None));
    assert_eq!(root_around(&lab.home, &lab.home).await?, Around::Home);

    let shop = lab.repository("people/me/shop")?;
    let found = root_around(&shop, &lab.home).await?;
    assert_eq!(found, root(&shop, whole(&shop.join(".git"))));

    // This one is around the home folder, and the notes are not in the home folder.
    lab.git(&lab.place, &["init", "--quiet"])?;
    let notes = lab.place.join("notes");
    fs::create_dir(&notes)?;
    assert_eq!(root_around(&notes, &lab.home).await?, root(&notes, None));
    Ok(())
}

#[tokio::test]
async fn nobody_looks_at_the_home_folder_or_a_whole_disk() -> TestResult {
    let lab = Lab::new()?;
    let link = lab.place.join("link");
    symlink(&lab.home, &link)?;
    for (folder, expected) in [
        (lab.home.as_path(), Around::Home),
        (&link, Around::Home),
        (&lab.place.join("people"), Around::AboveHome),
        (&lab.place, Around::AboveHome),
        (Path::new("/"), Around::Disk),
    ] {
        let found = root_around(folder, &lab.home).await?;
        assert_eq!(found, expected, "{}", folder.display());

        // The home folder can have a link in its path, too.
        let found = root_around(folder, &link).await?;
        assert_eq!(found, expected, "{}", folder.display());
    }
    Ok(())
}

/// The volume with all that changes also stands in a folder of the one that macOS starts from.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_home_folder_has_many_spellings() -> TestResult {
    let lab = Lab::new()?;
    let volume = Path::new("/System/Volumes/Data").join(lab.place.strip_prefix("/")?);
    for place in [lab.place.join("PEOPLE"), volume.join("people")] {
        let home = place.join("me");
        assert_eq!(root_around(&home, &lab.home).await?, Around::Home);
        assert_eq!(root_around(&lab.home, &home).await?, Around::Home);
        assert_eq!(root_around(&place, &lab.home).await?, Around::AboveHome);
    }
    Ok(())
}

/// Git stops here, and does not go on to the folders around. A worktree has such a file when its repository
/// has been moved.
#[tokio::test]
async fn a_file_that_leads_to_no_repository_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let inner = shop.join("inner");
    let source = inner.join("src");
    fs::create_dir_all(&source)?;
    let place = inner.join(".git");
    let nowhere = |path: &str| format!("{}/{path} is no repository", inner.display());
    for (text, reason) in [
        ("gitdir: ../gone\n", nowhere("../gone")),
        ("gitdir: src\n", nowhere("src")),
        ("gitdir: \n", nowhere("")),
        ("hello", "it does not name a folder".to_owned()),
        ("", "it does not name a folder".to_owned()),
    ] {
        fs::write(&place, text)?;
        let words = format!("{}: {reason}", place.display());
        for folder in [&inner, &source] {
            assert!(lab.git(folder, &["rev-parse"]).is_err(), "{text:?}");
            let error = root_around(folder, &lab.home).await.err();
            assert_eq!(error.ok_or(text)?.to_string(), words);
        }
    }
    Ok(())
}

#[tokio::test]
async fn what_leads_nowhere_is_no_repository() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let inner = shop.join("inner");
    let place = inner.join(".git");
    fs::create_dir(&inner)?;
    symlink("gone", &place)?;
    assert_eq!(repository_in(&inner).await?, None);
    fs::remove_file(&place)?;
    // Opening a pipe waits until somebody writes into it.
    assert!(Command::new("mkfifo").arg(&place).status()?.success());
    assert_eq!(repository_in(&inner).await?, None);
    fs::remove_file(&place)?;
    fs::create_dir(&place)?;
    assert_eq!(repository_in(&inner).await?, None);

    // So the one around it counts.
    let found = root_around(&inner, &lab.home).await?;
    assert_eq!(found, root(&shop, whole(&shop.join(".git"))));
    Ok(())
}

#[tokio::test]
async fn a_repository_is_what_git_takes_for_one() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let inner = shop.join("inner");
    for (change, is_one) in [
        (":", true),
        ("rm -r refs", false),
        ("rm -r objects", false),
        ("rm HEAD", false),
        (": > HEAD", false),
        ("echo hello > HEAD", false),
        ("echo 'ref: refs/heads/gone' > HEAD", true),
        ("echo ref:refs/heads/main > HEAD", true),
        ("echo 'ref: main' > HEAD", false),
        ("printf %040d 7 > HEAD", true),
        ("printf %039d 7 > HEAD", false),
        ("printf %40s name > HEAD", false),
        ("rm HEAD; ln -s refs/heads/gone HEAD", true),
        ("mv HEAD other; ln -s other HEAD", false),
    ] {
        lab.git(&shop, &["init", "--quiet", "inner"])?;
        Lab::shell(&inner.join(".git"), change)?;
        let top = lab.git(&inner, &["rev-parse", "--show-toplevel"])?;
        assert_eq!(Path::new(&top) == inner, is_one, "{change}");

        let found = repository_in(&inner).await?;

        let git = whole(&inner.join(".git"));
        assert_eq!(found, git.filter(|_| is_one), "{change}");
        fs::remove_dir_all(inner.join(".git"))?;
    }
    Ok(())
}

/// From a closed one Git goes on to the folders around, also from the folder itself. There, nobody would know
/// why its repository does not count. At everything else that cannot be read, Git stops.
#[tokio::test]
async fn what_cannot_be_read_is_an_error() -> TestResult {
    let lab = Lab::new()?;
    let work = lab.repository("work")?;
    let shop = lab.repository("work/shop")?;
    let source = shop.join("src");
    fs::create_dir(&source)?;
    let around = root(&work, whole(&work.join(".git")));
    let closed_repository = format!("{}: {CLOSED}", shop.join("all").display());
    for (change, back, reason, goes_on) in [
        ("chmod 0 .git", "chmod 755 .git", CLOSED, true),
        ("chmod 0 .git/HEAD", "chmod 644 .git/HEAD", CLOSED, true),
        (
            "mkdir .git/commondir",
            "rmdir .git/commondir",
            "Is a directory (os error 21)",
            false,
        ),
        (
            "mv .git all; echo 'gitdir: all' > .git; chmod 0 .git",
            "rm -f .git; mv all .git",
            CLOSED,
            false,
        ),
        (
            "mv .git all; echo 'gitdir: all' > .git; chmod 0 all",
            "chmod 755 all; rm .git; mv all .git",
            &closed_repository,
            false,
        ),
    ] {
        Lab::shell(&shop, change)?;
        let top = lab.git(&source, &["rev-parse", "--show-toplevel"]);
        let here = root_around(&shop, &lab.home).await;
        let inside = root_around(&source, &lab.home).await;
        Lab::shell(&shop, back)?;

        let words = format!("{}: {reason}", shop.join(".git").display());
        assert_eq!(here.err().ok_or(change)?.to_string(), words, "{change}");
        if goes_on {
            assert_eq!(Path::new(&top?), work, "{change}");
            assert_eq!(inside?, around, "{change}");
        } else {
            assert!(top.is_err(), "{change}");
            assert_eq!(inside.err().ok_or(change)?.to_string(), words, "{change}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_pipe_in_the_place_of_a_file_is_not_waited_for() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let pipe = shop.join(".git/commondir");
    assert!(Command::new("mkfifo").arg(&pipe).status()?.success());

    let found = timeout(Duration::from_secs(20), repository_in(&shop)).await;

    // Lets go of a thread that waits, or this test would never end.
    drop(OpenOptions::new().read(true).write(true).open(&pipe)?);
    assert_eq!(found??, whole(&shop.join(".git")));
    Ok(())
}

#[tokio::test]
async fn the_folder_of_a_repository_can_be_somewhere_else() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let elsewhere = lab.place.join("else where");
    fs::rename(shop.join(".git"), &elsewhere)?;
    symlink(&elsewhere, shop.join(".git"))?;
    assert_eq!(repository_in(&shop).await?, whole(&elsewhere));

    fs::remove_file(shop.join(".git"))?;
    for text in ["gitdir: ../else where\n", "gitdir: ../else where\r\n"] {
        fs::write(shop.join(".git"), text)?;
        assert_eq!(repository_in(&shop).await?, whole(&elsewhere), "{text:?}");
    }
    Ok(())
}

//! What others do while a snapshot is made, or right after it.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use evomix_host::changes::Git;
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{Lab, expected, program, snapshot_of, start, taken, write};

/// The `git` of this person. Once the file `armed` is there, this file goes away right before the next command with
/// the word `from`, and comes back right after the next one with the word `until`.
async fn git_that_misses(lab: &Lab, file: &Path, [from, until]: [&str; 2]) -> TestResult<Git> {
    let git = lab.found_git(None).await?;
    let script = format!(
        r#"case " $* " in *" {from} "*) [ ! -e "{armed}" ] || {{ rm "{armed}"; mv "{file}" "{away}"; }};; esac
"{git}" "$@"; code=$?
case " $* " in *" {until} "*) [ ! -e "{away}" ] || mv "{away}" "{file}";; esac
exit $code"#,
        armed = lab.place.join("armed").display(),
        file = file.display(),
        away = lab.place.join("away").display(),
        git = git.path().display()
    );
    let folder = lab.place.join("unlucky");
    program(&folder, "git", &script)?;
    lab.found_git(Some(&folder)).await
}

/// Some editors delete a file before they write it again, and so does Git when somebody goes to another branch.
/// Without this, the file would be new in the next snapshot.
#[tokio::test]
async fn a_file_that_is_away_for_a_moment_is_there() -> TestResult {
    for moment in [
        // While Git looks for differences.
        ["status", "status"],
        // Until the host has looked, too, and has taken it out.
        ["status", "--index-info"],
        // While Git reads it.
        ["--add", "--add"],
    ] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        write(&shop, &[("file.txt", "two"), ("new.txt", "new")])?;
        let git = git_that_misses(&lab, &shop.join("file.txt"), moment).await?;
        let store = lab.store_with(&shop, git).await?;
        write(&lab.place, &[("armed", "")])?;

        let found = taken(&lab, &store).await?;

        let all = expected(&[("file.txt", "two"), ("new.txt", "new")]);
        assert_eq!(found, all, "{moment:?}");
        assert!(!lab.place.join("armed").exists(), "{moment:?}");
    }
    Ok(())
}

/// Only the index of EvoMix has this file.
#[tokio::test]
async fn a_new_file_that_is_away_for_a_moment_is_there() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("new.txt", "one")])?;
    let moment = ["status", "--index-info"];
    let git = git_that_misses(&lab, &shop.join("new.txt"), moment).await?;
    let store = lab.store_with(&shop, git).await?;
    taken(&lab, &store).await?;
    write(&shop, &[("new.txt", "two")])?;
    write(&lab.place, &[("armed", "")])?;

    let found = taken(&lab, &store).await?;

    let all = expected(&[("file.txt", "one\n"), ("new.txt", "two")]);
    assert_eq!(found, all);
    assert!(!lab.place.join("armed").exists());
    Ok(())
}

/// As a new file, Git would ignore it.
#[tokio::test]
async fn a_known_file_that_is_away_for_a_moment_stays_known() -> TestResult {
    for moment in [
        ["status", "status"],
        ["status", "--index-info"],
        ["--add", "--add"],
    ] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        write(&shop, &[("known.log", "one")])?;
        lab.commit(&shop)?;
        write(&shop, &[(".gitignore", "*.log\n"), ("known.log", "two")])?;
        let git = git_that_misses(&lab, &shop.join("known.log"), moment).await?;
        let store = lab.store_with(&shop, git).await?;
        write(&lab.place, &[("armed", "")])?;

        let found = taken(&lab, &store).await?;

        let found = found.get("known.log").map(String::as_str);
        assert_eq!(found, Some("two"), "{moment:?}");
        assert!(!lab.place.join("armed").exists(), "{moment:?}");
    }
    Ok(())
}

/// Git knows a file as long as it is in the index of the repository. As a new one, it could be ignored, or have
/// another name.
#[tokio::test]
async fn git_still_knows_a_file_that_comes_back() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let known = [
        "dist/app.js",
        "dist/deep/er.js",
        "dist/link.js",
        "Docs/a.md",
    ];
    write(&shop, &known.map(|name| (name, "one")))?;
    lab.commit(&shop)?;
    let ignored = ("dist/new.js", "ignored");
    write(&shop, &[(".gitignore", "dist/\n"), ignored])?;
    let store = lab.store(&shop).await?;
    let before = snapshot_of(&store).await?.tree;
    assert_eq!(before.as_str(), lab.tree_of_git(&shop)?);

    Lab::shell(&shop, "rm -r dist Docs")?;
    assert_eq!(taken(&lab, &store).await?.len(), 2);

    let files = [("dist/app.js", "one"), ("dist/deep/er.js", "two")];
    write(&shop, &files)?;
    write(&shop, &[ignored, ("docs/a.md", "one")])?;
    symlink("app.js", shop.join("dist/link.js"))?;
    let back = snapshot_of(&store).await?.tree;
    assert_eq!(back.as_str(), lab.tree_of_git(&shop)?);
    assert_eq!(lab.entries(&back)?.len(), 6);
    Ok(())
}

#[tokio::test]
async fn a_file_that_gets_another_name_meanwhile_is_there() -> TestResult {
    for has_looked in [false, true] {
        let lab = Lab::new()?;
        let shop = lab.repository("shop")?;
        write(&shop, &[("file.txt", "two")])?;
        let moves = format!(
            r#"cd "{}"; [ ! -e file.txt ] || mv file.txt moved.txt"#,
            shop.display()
        );
        let git = if has_looked {
            lab.git_with("--add", &format!("({moves})")).await?
        } else {
            let script = format!(r#"case " $* " in *" status "*) {moves};; esac"#);
            git_and_then(&lab, &script).await?
        };
        let store = lab.store_with(&shop, git).await?;

        let found = taken(&lab, &store).await?;

        let all = expected(&[("moved.txt", "two")]);
        assert_eq!(found, all, "the host has looked: {has_looked}");
    }
    Ok(())
}

/// Git has read the old name of this folder, and cannot open it any more.
#[tokio::test]
async fn a_folder_that_gets_another_name_meanwhile_is_there() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let moving = lab.place.join("moving");
    write(&moving, &[("new.txt", "new")])?;
    let script = format!(
        r#"case " $* " in *" status "*) [ ! -e "{moving}" ] || {{
  mv "{moving}" "{shop}/moved"
  echo "warning: could not open directory 'src/': No such file or directory" >&2
}};; esac"#,
        moving = moving.display(),
        shop = shop.display()
    );
    let store = lab
        .store_with(&shop, git_and_then(&lab, &script).await?)
        .await?;

    let found = taken(&lab, &store).await?;

    let all = expected(&[("file.txt", "one\n"), ("moved/new.txt", "new")]);
    assert_eq!(found, all);
    Ok(())
}

/// The new index has the size, the time and the number of the old one.
#[tokio::test]
async fn every_change_of_the_index_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(
        &shop,
        &[(".gitignore", "*.log"), ("a.log", "a"), ("b.log", "b")],
    )?;
    let (index, other) = (shop.join(".git/index"), lab.place.join("other"));
    fs::copy(&index, &other)?;
    let mut adds = lab.git_command(&shop);
    adds.env("GIT_INDEX_FILE", &other);
    assert!(adds.args(["add", "--force", "b.log"]).status()?.success());
    lab.git(&shop, &["add", "--force", "a.log"])?;
    let store = lab.store(&shop).await?;
    let known = taken(&lab, &store).await?;
    assert!(known.contains_key("a.log") && !known.contains_key("b.log"));

    let about = fs::metadata(&index)?;
    let mut file = File::options().write(true).open(&index)?;
    file.write_all(&fs::read(&other)?)?;
    file.set_modified(about.modified()?)?;
    let now = fs::metadata(&index)?;
    assert_eq!((now.len(), now.ino()), (about.len(), about.ino()));

    let known = taken(&lab, &store).await?;
    assert!(known.contains_key("b.log") && !known.contains_key("a.log"));
    Ok(())
}

#[tokio::test]
async fn a_locked_or_moving_index_does_no_harm() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    for number in 0..200 {
        write(&shop, &[(&format!("{number}.txt"), "text")])?;
    }
    lab.commit(&shop)?;
    write(&shop, &[("file.txt", "two\n"), ("new.txt", "new")])?;
    let store = lab.store(&shop).await?;
    let lock = shop.join(".git/index.lock");
    fs::write(&lock, "")?;
    let before = snapshot_of(&store).await?;
    assert_eq!(before.gaps, []);
    assert!(lock.exists());
    fs::remove_file(lock)?;
    assert_eq!(before.tree.as_str(), lab.tree_of_git(&shop)?);

    let script = "while :; do git add --all && git reset --quiet; done";
    let mut others = start("sh", &shop);
    others
        .args(["-c", script])
        .env("HOME", &lab.home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let mut others = others.process_group(0).spawn()?;
    let mut trees = Vec::new();
    for _ in 0..30 {
        trees.push(snapshot_of(&store).await);
    }
    let running = others.try_wait()?.is_none();
    Command::new("kill")
        .args(["-9", "--", &format!("-{}", others.id())])
        .status()?;
    others.wait()?;

    assert!(running);
    for snapshot in trees {
        assert_eq!(snapshot?, before);
    }
    Ok(())
}

/// The `git` of this person, with a script that runs after each command.
async fn git_and_then(lab: &Lab, script: &str) -> TestResult<Git> {
    let git = lab.found_git(None).await?;
    let script = format!("\"{}\" \"$@\" || exit\n{script}", git.path().display());
    let folder = lab.place.join("unlucky");
    program(&folder, "git", &script)?;
    lab.found_git(Some(&folder)).await
}

/// The file changes after Git has read it and before the index is there, with the same size and in the same
/// second.
#[tokio::test]
async fn a_change_while_git_writes_its_index_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let (file, done) = (shop.join("file.txt"), lab.place.join("done"));
    // The index comes more than two seconds after the change, because it is set back by one.
    let script = format!(
        r#"for word; do case $word in --git-dir=*) index=${{word#*=}}/index;; esac; done
case " $* " in *" update-index "*" --stdin "*) [ -e "{done}" ] || {{
  printf two > "{file}"; touch "{done}"; sleep 2.2; touch "$index"
}};; esac"#,
        file = file.display(),
        done = done.display()
    );
    let store = lab
        .store_with(&shop, git_and_then(&lab, &script).await?)
        .await?;
    loop {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        // On Linux, the times of files can be some milliseconds behind the clock.
        let rest = Duration::from_millis(1020) - Duration::from_nanos(now.subsec_nanos().into());
        sleep(rest).await;
        fs::write(&file, "one")?;
        let written = fs::metadata(&file)?.ctime();

        let first = taken(&lab, &store).await?;
        let second = taken(&lab, &store).await?;

        assert_eq!((&*first["file.txt"], &*second["file.txt"]), ("one", "two"));
        if fs::metadata(&file)?.ctime() == written {
            return Ok(());
        }
        fs::remove_file(&done)?;
    }
}

/// Git has seen a file, and then there is a folder.
#[tokio::test]
async fn a_folder_that_comes_meanwhile_counts() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("file.txt", "two")])?;
    let script = format!(
        r#"[ -d "{file}" ] || {{ rm "{file}"; mkdir "{file}"; printf three > "{file}/inner"; }}"#,
        file = shop.join("file.txt").display()
    );
    let script = format!(r#"case " $* " in *" status "*) {script};; esac"#);
    let store = lab
        .store_with(&shop, git_and_then(&lab, &script).await?)
        .await?;

    let found = taken(&lab, &store).await?;

    assert_eq!(found, expected(&[("file.txt/inner", "three")]));
    Ok(())
}

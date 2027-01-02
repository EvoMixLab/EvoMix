//! How often the host tries to take a snapshot, how long that takes, and what it says when it has to go on.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use evomix_host::changes::{GitError, SnapshotGap};
use tokio::time::sleep;

use crate::TestResult;
use crate::support::{Lab, expected, program, snapshot_of, taken, taken_with_gaps, write};

/// Files come and go while Git reads them, and then it gives up.
#[tokio::test]
async fn a_failure_that_passes_does_no_harm() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("new.txt", "new")])?;
    let once = lab.place.join("once").display().to_string();
    let script = format!(r#"[ -e "{once}" ] || {{ touch "{once}"; exit 1; }}"#);
    let store = lab
        .store_with(&shop, lab.git_with("update-index", &script).await?)
        .await?;

    let all = expected(&[("file.txt", "one\n"), ("new.txt", "new")]);
    assert_eq!(taken(&lab, &store).await?, all);
    assert!(Path::new(&once).exists());
    Ok(())
}

/// While the file `busy` is there, something makes another file and deletes it again during every look of Git, so that
/// no try is good enough. Two files are away until the host has taken them out in the last one.
#[tokio::test]
async fn what_the_last_try_has_missed_is_a_gap() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("new.txt", "new")])?;
    let (busy, away) = (lab.place.join("busy"), lab.place.join("away"));
    fs::create_dir(&away)?;
    let git = lab.found_git(None).await?;
    let script = format!(
        r#"[ -e "{busy}" ] || exec "{git}" "$@"
case " $* " in *" status "*)
  touch "{shop}/work.tmp"
  [ ! -e "{shop}/new.txt" ] || mv "{shop}/file.txt" "{shop}/new.txt" "{away}";;
esac
"{git}" "$@"; code=$?
case " $* " in
*" status "*) rm "{shop}/work.tmp";;
*" --index-info "*) mv "{away}/file.txt" "{away}/new.txt" "{shop}";;
esac
exit $code"#,
        busy = busy.display(),
        git = git.path().display(),
        shop = shop.display(),
        away = away.display()
    );
    let folder = lab.place.join("unlucky");
    program(&folder, "git", &script)?;
    let store = lab
        .store_with(&shop, lab.found_git(Some(&folder)).await?)
        .await?;
    let all = taken(&lab, &store).await?;
    assert_eq!(all.len(), 2);
    fs::write(&busy, "")?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    let names = ["file.txt", "new.txt", "work.tmp"]
        .map(str::to_owned)
        .into();
    assert_eq!(gaps, [SnapshotGap::Unreadable { names }], "{found:?}");
    assert!(shop.join("file.txt").exists() && shop.join("new.txt").exists());
    fs::remove_file(&busy)?;
    assert_eq!(taken(&lab, &store).await?, all);
    Ok(())
}

/// A compiler, for example, makes files and deletes them again all the time.
#[tokio::test]
async fn files_that_go_while_git_reads_them_do_no_harm() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    write(&shop, &[("known.tmp", "one")])?;
    lab.commit(&shop)?;
    write(&shop, &[("file.txt", "two"), ("new.txt", "new")])?;
    write(&shop, &[("known.tmp", "two")])?;
    for number in 0..8 {
        write(&shop, &[(&format!("{number}.tmp"), "text")])?;
    }
    // One more each time.
    let script = format!(
        r#"for file in "{}"/*.tmp; do rm -f "$file"; break; done"#,
        shop.display()
    );
    let store = lab
        .store_with(&shop, lab.git_with("--add", &script).await?)
        .await?;

    let (found, gaps) = taken_with_gaps(&lab, &store).await?;

    let all = expected(&[("file.txt", "two"), ("new.txt", "new")]);
    assert_eq!(found, all);
    assert!(!shop.join("known.tmp").exists());
    // Those of the last try can have got another name.
    let names = ["4.tmp", "5.tmp", "6.tmp", "7.tmp", "known.tmp"];
    let names = names.map(str::to_owned).into();
    assert_eq!(gaps, [SnapshotGap::Unreadable { names }]);
    Ok(())
}

/// Other programs make and delete folders, or put a file in their place. Only the last try has to go on without them.
#[tokio::test]
async fn a_folder_that_goes_meanwhile_is_a_gap_only_at_the_end() -> TestResult {
    for reason in ["No such file or directory", "Not a directory"] {
        for times in [4, 5] {
            let lab = Lab::new()?;
            let shop = lab.repository("shop")?;
            let warning = format!("warning: could not open directory 'gone/': {reason}");
            let script = format!(
                r#"echo >> "{count}"; [ $(wc -l < "{count}") -gt {times} ] || echo "{warning}" >&2"#,
                count = lab.place.join("count").display()
            );
            let store = lab
                .store_with(&shop, lab.git_with("status", &script).await?)
                .await?;

            let gaps = snapshot_of(&store).await?.gaps;

            let names = vec!["gone/".to_owned()];
            let at_the_end = [SnapshotGap::Unreadable { names }];
            let all = if times == 5 { &at_the_end[..] } else { &[] };
            assert_eq!(gaps, all, "{reason}, {times} times");
        }
    }
    Ok(())
}

/// Waiting for the one before counts, too.
#[tokio::test]
async fn takes_at_most_ten_seconds() -> TestResult {
    let lab = Lab::new()?;
    let shop = lab.repository("shop")?;
    let started = lab.place.join("started");
    let script = format!(r#"echo $$ >> "{}"; sleep 6"#, started.display());
    let git = lab.git_with("status", &script).await?;
    let (one, other) = (
        lab.store_with(&shop, git.clone()).await?,
        lab.store_with(&shop, git).await?,
    );
    let begun = Instant::now();

    let (one, other) = tokio::join!(snapshot_of(&one), snapshot_of(&other));

    let took = begun.elapsed().as_secs();
    assert!((10..15).contains(&took), "{took} seconds");
    assert_eq!(one?.tree.as_str(), lab.tree_of_git(&shop)?);
    assert_eq!(other.err(), Some(GitError::TimedOut));
    let started = fs::read_to_string(started)?;
    assert_eq!(started.lines().count(), 2);
    for number in started.lines() {
        let begun = Instant::now();
        while Command::new("kill")
            .args(["-0", number])
            .output()?
            .status
            .success()
        {
            assert!(
                begun.elapsed() < Duration::from_secs(10),
                "{number} still runs"
            );
            sleep(Duration::from_millis(20)).await;
        }
    }
    // The next one begins again.
    let store = lab.store(&shop).await?;
    assert_eq!(
        taken(&lab, &store).await?,
        expected(&[("file.txt", "one\n")])
    );
    Ok(())
}

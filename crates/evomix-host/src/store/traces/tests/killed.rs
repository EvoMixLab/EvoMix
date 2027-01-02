//! Kills a program after each step of a deletion, and after each step of the start that follows it.

use std::env;
use std::future::pending;
use std::process::Stdio;
use std::time::Duration;

use sqlx::AssertSqlSafe;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::{sleep, timeout};

use super::*;

/// Where the program that is killed has its database, and how far it gets.
const DATA: &str = "EVOMIX_TEST_DATA";
const STEPS: &str = "EVOMIX_TEST_STEPS";

/// The rows, the copies, and the log. Everything after them belongs to the next start.
const DELETING: usize = 3;

/// The third session that is deleted. Without any step, the transaction that deletes it never ends.
const STUCK: usize = 5;

#[tokio::test]
#[ignore = "runs until it is killed"]
async fn an_app_that_gets_this_far() -> Tried {
    let folder = PathBuf::from(env::var_os(DATA).ok_or("there is no folder")?);
    let steps: usize = env::var(STEPS)?.parse()?;
    let store = Store::open(&database(&folder)).await?;
    let attachments = Attachments::open(&store).await?;
    for number in (0..SESSIONS).filter(is_deleted) {
        if steps == 0 && number == STUCK {
            println!("\nready");
        }
        store.delete(&session(&word(number))).await?;
    }
    if steps > 1 {
        assert_eq!(attachments.clean().await, []);
    }
    if steps > 2 {
        store.empty_log().await?;
    }
    for statement in WRITE_ANEW.iter().take(steps.saturating_sub(DELETING)) {
        store.run(statement).await?;
    }
    println!("\nready");
    pending().await
}

/// Runs the program until it has done these steps, and kills it.
async fn kill_after(steps: usize, folder: &Path) -> Tried {
    let name = "store::traces::tests::killed::an_app_that_gets_this_far";
    let mut program = Command::new(env::current_exe()?)
        .args([name, "--exact", "--ignored", "--nocapture"])
        .env(DATA, folder)
        .env(STEPS, steps.to_string())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let output = program.stdout.take().ok_or("the program has no output")?;
    let mut lines = BufReader::new(output).lines();
    while lines.next_line().await?.ok_or("the program has ended")? != "ready" {}
    if steps == 0 {
        // Then it is in the middle of the transaction.
        sleep(Duration::from_millis(300)).await;
    }
    program.kill().await?;
    Ok(())
}

/// Keeps the transaction that deletes this session from ending.
async fn hold_up_the_deletion_of(number: usize, folder: &Path) -> Tried {
    let store = Store::open(&database(folder)).await?;
    let session = session(&word(number)).0;
    let endless = format!(
        "CREATE TRIGGER endless AFTER DELETE ON session WHEN OLD.id = '{session}' \
         BEGIN SELECT count(*) FROM ( \
             WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n); END;"
    );
    let endless = raw_sql(AssertSqlSafe(endless));
    endless.execute(&store.pool).await?;
    store.close().await;
    Ok(())
}

#[tokio::test]
async fn a_session_is_whole_or_gone_wherever_the_app_is_killed() -> Tried {
    let original = tempfile::tempdir()?;
    write(original.path()).await?;
    let store = Store::open(&database(original.path())).await?;
    let before = everything(&store).await?;
    store.close().await;
    for steps in 0..=DELETING + WRITE_ANEW.len() {
        println!("killed after {steps} steps");
        let folder = tempfile::tempdir()?;
        let folder = folder.path();
        let mut copy = Command::new("cp");
        copy.arg("-R").arg(original.path().join(".")).arg(folder);
        assert!(copy.status().await?.success());
        let mut gone: Vec<_> = (0..SESSIONS).filter(is_deleted).collect();
        if steps == 0 {
            gone.truncate(2);
            hold_up_the_deletion_of(STUCK, folder).await?;
        }

        if steps > DELETING {
            // So that the next start finds as much as there can be.
            timeout(Duration::from_secs(60), kill_after(1, folder)).await??;
        }
        timeout(Duration::from_secs(60), kill_after(steps, folder)).await??;

        // The new file is in the log at first, and the old one keeps its gaps until that is emptied.
        let is_written_anew = steps > DELETING + 1;
        assert_eq!(traces(folder, &gone)? == 0, is_written_anew);
        assert_clean_after_start(folder, before.clone(), &gone).await?;
    }
    Ok(())
}

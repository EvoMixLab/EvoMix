//! Following a transcript file on the real file system.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;
use tokio::time::timeout;

use super::Follower;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// How long a test waits before it decides that nothing arrived.
const QUIET: Duration = Duration::from_millis(250);

/// How long a test waits for something that should arrive.
const PATIENCE: Duration = Duration::from_secs(10);

fn folder() -> TestResult<(TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.jsonl");
    Ok((dir, path))
}

fn append(path: &Path, text: &str) -> TestResult {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.flush()?;
    Ok(())
}

fn lines(lines: &[&str]) -> Vec<Vec<u8>> {
    lines.iter().map(|line| line.as_bytes().to_vec()).collect()
}

#[tokio::test]
async fn a_new_file_is_read_from_its_start() -> TestResult {
    let (_dir, path) = folder()?;
    let mut follower = Follower::new(&path, 0).await?;

    append(&path, "one\ntwo\n")?;

    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&["one", "two"]));
    Ok(())
}

#[tokio::test]
async fn a_missing_file_is_waited_for() -> TestResult {
    let (_dir, path) = folder()?;
    let mut follower = Follower::new(&path, 0).await?;
    let reading = tokio::spawn(async move { follower.next_lines().await });

    tokio::time::sleep(Duration::from_millis(50)).await;
    append(&path, "first\n")?;

    let arrived = timeout(PATIENCE, reading).await???;
    assert_eq!(arrived, lines(&["first"]));
    Ok(())
}

#[tokio::test]
async fn appended_lines_are_read_without_reading_earlier_bytes_again() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "one\n")?;
    let mut follower = Follower::new(&path, 0).await?;
    assert_eq!(follower.drain().await?, lines(&["one"]));
    let read_before = follower.read_bytes();

    append(&path, "two\nthree\n")?;
    let arrived = timeout(PATIENCE, follower.next_lines()).await??;

    assert_eq!(arrived, lines(&["two", "three"]));
    assert_eq!(
        follower.read_bytes(),
        read_before + "two\nthree\n".len() as u64
    );
    Ok(())
}

#[tokio::test]
async fn a_partial_line_waits_for_its_newline() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "part")?;
    let mut follower = Follower::new(&path, 0).await?;

    assert!(timeout(QUIET, follower.next_lines()).await.is_err());

    append(&path, "ial\n")?;
    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&["partial"]));
    Ok(())
}

#[tokio::test]
async fn a_replaced_file_is_read_from_its_start() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "old\n")?;
    let mut follower = Follower::new(&path, 0).await?;
    assert_eq!(follower.drain().await?, lines(&["old"]));

    let temporary = path.with_extension("new");
    append(&temporary, "replaced\n")?;
    std::fs::rename(&temporary, &path)?;

    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&["replaced"]));
    Ok(())
}

#[tokio::test]
async fn a_cut_file_is_read_from_its_start() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "a long first line\n")?;
    let mut follower = Follower::new(&path, 0).await?;
    assert_eq!(follower.drain().await?, lines(&["a long first line"]));

    std::fs::write(&path, "s\n")?;

    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&["s"]));
    Ok(())
}

#[tokio::test]
async fn drain_reads_what_is_there_now_without_waiting() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "one\n")?;
    let mut follower = Follower::new(&path, 0).await?;

    assert_eq!(follower.drain().await?, lines(&["one"]));
    assert!(follower.drain().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_growing_file_is_never_read_twice() -> TestResult {
    let (_dir, path) = folder()?;
    let mut written = 0_u64;
    let mut follower = Follower::new(&path, 0).await?;
    for round in 0..5 {
        let mut batch = String::new();
        for number in 0..200 {
            batch.push_str(&format!(
                "{{\"type\":\"api-request-blob\",\"round\":{round},\"number\":{number},\"pad\":\"{}\"}}\n",
                "x".repeat(80)
            ));
        }
        written += batch.len() as u64;
        append(&path, &batch)?;
        let arrived = timeout(PATIENCE, follower.next_lines()).await??;
        assert_eq!(arrived.len(), 200);
        assert_eq!(follower.read_bytes(), written);
    }
    Ok(())
}

#[tokio::test]
async fn a_follower_started_at_an_offset_reads_only_what_comes_after_it() -> TestResult {
    let (_dir, path) = folder()?;
    let earlier = "old one\nold two\n";
    append(&path, earlier)?;
    let mut follower = Follower::new(&path, earlier.len() as u64).await?;

    assert!(
        follower.drain().await?.is_empty(),
        "nothing read before the offset"
    );

    append(&path, "new one\n")?;
    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&["new one"]));
    assert_eq!(follower.read_bytes(), "new one\n".len() as u64);
    Ok(())
}

#[tokio::test]
async fn a_file_replaced_by_a_directory_is_an_error() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "one\n")?;
    let mut follower = Follower::new(&path, 0).await?;
    assert_eq!(follower.drain().await?, lines(&["one"]));

    std::fs::remove_file(&path)?;
    std::fs::create_dir(&path)?;

    let arrived = timeout(PATIENCE, follower.next_lines()).await?;
    assert!(arrived.is_err(), "a directory cannot be read: {arrived:?}");
    Ok(())
}

#[tokio::test]
async fn a_line_bigger_than_one_read_is_read_whole() -> TestResult {
    let (_dir, path) = folder()?;
    let mut follower = Follower::new(&path, 0).await?;
    let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(200_000));

    append(&path, &format!("{big}\nafter\n"))?;
    let arrived = timeout(PATIENCE, follower.next_lines()).await??;
    assert_eq!(arrived, lines(&[big.as_str(), "after"]));
    Ok(())
}

#[tokio::test]
async fn a_file_removed_after_it_was_read_is_an_error() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "one\n")?;
    let mut follower = Follower::new(&path, 0).await?;
    assert_eq!(follower.drain().await?, lines(&["one"]));

    std::fs::remove_file(&path)?;

    let arrived = timeout(PATIENCE, follower.next_lines()).await?;
    assert!(
        arrived.is_err(),
        "a transcript that is gone cannot be read: {arrived:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_follower_started_past_the_end_waits_instead_of_reading_from_the_start() -> TestResult {
    let (_dir, path) = folder()?;
    append(&path, "old\n")?;
    let mut follower = Follower::new(&path, 10).await?;

    assert!(follower.drain().await?.is_empty());
    assert!(timeout(QUIET, follower.next_lines()).await.is_err());
    Ok(())
}

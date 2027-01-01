use std::ffi::OsStr;
use std::fmt::Debug;
use std::io;
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::pin::pin;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use rustix::termios::{OptionalActions, tcgetattr, tcgetpgrp, tcgetwinsize, tcsetattr, ttyname};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};

use evomix_host::Pty;

use crate::TestResult;
use crate::support::in_time;

/// Starts a shell on the slave, with the terminal in raw mode so that bytes pass through as sent.
/// Dropping the child kills it.
pub async fn spawn_on(slave: OwnedFd, script: &str) -> io::Result<Child> {
    let command = format!("stty raw -echo; {script}");
    let mut process = Command::new("/bin/sh");
    process
        .args(["-c", &command])
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave)
        .kill_on_drop(true);
    process.spawn()
}

/// Reads until `expected` has arrived, and returns everything that came up to its end.
async fn read_until(pty: &Pty, expected: &[u8]) -> TestResult<Vec<u8>> {
    let read = async {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        while !got.windows(expected.len()).any(|window| window == expected) {
            let count = pty.read(&mut buf).await?;
            assert!(count > 0, "the terminal ended before {expected:?} arrived");
            got.extend_from_slice(&buf[..count]);
        }
        Ok::<_, io::Error>(got)
    };
    Ok(in_time(read).await??)
}

#[tokio::test]
async fn the_terminal_has_the_size_it_was_opened_with() -> TestResult {
    let (_pty, slave) = Pty::open(50, 200)?;
    let size = tcgetwinsize(&slave)?;
    assert_eq!((size.ws_row, size.ws_col), (50, 200));

    let (pty, slave) = Pty::open(50, 200)?;
    let mut child = spawn_on(slave, "stty size").await?;
    assert_eq!(read_until(&pty, b"50 200\n").await?, b"50 200\n");
    assert!(child.wait().await?.success());
    Ok(())
}

#[tokio::test]
async fn a_new_size_reaches_the_program() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    pty.resize(40, 120)?;
    let size = tcgetwinsize(&slave)?;
    assert_eq!((size.ws_row, size.ws_col), (40, 120));
    Ok(())
}

/// A session leader without a terminal must not get the slave as its controlling terminal.
#[tokio::test]
#[ignore = "runs in a session of its own"]
async fn a_slave_opened_in_a_new_session_is_not_a_terminal_yet() -> TestResult {
    rustix::process::setsid()?;
    let (_pty, slave) = Pty::open(50, 200)?;
    assert!(
        tcgetpgrp(&slave).is_err(),
        "the slave became the controlling terminal"
    );
    Ok(())
}

#[tokio::test]
async fn opening_the_slave_does_not_make_it_the_controlling_terminal() -> TestResult {
    let test = "pty::a_slave_opened_in_a_new_session_is_not_a_terminal_yet";
    let output = crate::app::app(&std::env::current_exe()?, test)
        .output()
        .await?;
    assert!(
        output.status.success(),
        "the session leader's test failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[tokio::test]
async fn the_terminal_belongs_to_no_one_yet() -> TestResult {
    let (_pty, slave) = Pty::open(50, 200)?;
    assert!(tcgetpgrp(&slave).is_err());
    Ok(())
}

#[tokio::test]
async fn what_is_written_to_the_master_reaches_the_slave_and_comes_back() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    let mut child = spawn_on(slave, "printf ready; exec cat").await?;
    assert_eq!(read_until(&pty, b"ready").await?, b"ready");

    pty.write_all(b"hello, claude\n").await?;
    assert_eq!(
        read_until(&pty, b"hello, claude\n").await?,
        b"hello, claude\n"
    );

    child.kill().await?;
    Ok(())
}

#[tokio::test]
async fn a_large_write_waits_for_the_reader_and_arrives_whole() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    let file = tempfile::NamedTempFile::new()?;
    // The reader waits, so the write fills the terminal's buffer and has to wait for `writable`.
    let script = format!(
        "printf ready; sleep 0.3; head -c 70000 > '{}'",
        file.path().display()
    );
    let mut child = spawn_on(slave, &script).await?;
    assert_eq!(read_until(&pty, b"ready").await?, b"ready");

    let payload: Vec<u8> = (0..70_000u32)
        .map(|index| b'a' + (index % 26) as u8)
        .collect();
    let started = Instant::now();
    let first = pty.write(&payload).await?;
    assert!((1..=4096).contains(&first));
    pty.write_all(&payload[first..]).await?;
    assert!(started.elapsed() >= Duration::from_millis(150));
    assert!(child.wait().await?.success());
    assert_eq!(std::fs::read(file.path())?, payload);
    Ok(())
}

#[tokio::test]
async fn a_terminal_in_line_mode_is_not_ready_for_a_long_prompt() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    assert!(pty.in_line_mode()?);

    let mut child = spawn_on(slave, "printf ready; sleep 30").await?;
    assert_eq!(read_until(&pty, b"ready").await?, b"ready");
    assert!(!pty.in_line_mode()?);
    child.kill().await?;
    Ok(())
}

#[tokio::test]
async fn a_program_that_writes_a_lot_waits_until_the_host_reads() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    let payload = vec![b'x'; 1 << 20];
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(&payload)?;
    let script = format!("printf ready; cat '{}'", file.path().display());
    let mut child = spawn_on(slave, &script).await?;
    let first = read_until(&pty, b"ready").await?;

    sleep(Duration::from_millis(200)).await;
    let waiting = child.try_wait()?.is_none();
    assert!(
        waiting,
        "the program ended although nobody read the terminal"
    );

    let mut got = first.len() - b"ready".len();
    let mut buf = [0u8; 65536];
    while got < payload.len() {
        let count = pty.read(&mut buf).await?;
        assert!(count > 0);
        assert!(buf[..count].iter().all(|&byte| byte == b'x'));
        got += count;
    }
    assert!(child.wait().await?.success());
    Ok(())
}

#[tokio::test]
async fn the_terminal_ends_when_the_slave_is_closed() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    drop(slave);
    let mut buf = [0u8; 64];
    assert_eq!(pty.read(&mut buf).await?, 0);
    assert_eq!(pty.read(&mut buf).await?, 0);
    Ok(())
}

#[tokio::test]
async fn the_read_gives_what_the_program_wrote_and_then_ends() -> TestResult {
    let (pty, slave) = Pty::open(50, 200)?;
    let mut child = spawn_on(slave, "printf bye").await?;
    assert_eq!(read_until(&pty, b"bye").await?, b"bye");
    assert!(child.wait().await?.success());
    let mut buf = [0u8; 64];
    assert_eq!(pty.read(&mut buf).await?, 0);
    Ok(())
}

/// Runs this on a thread and a runtime of its own. A task that spins cannot be timed out on its own
/// thread.
fn on_its_own_thread<Work>(work: impl FnOnce() -> Work + Send + 'static) -> TestResult
where
    Work: Future<Output = TestResult>,
{
    let (sender, result) = channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let done = runtime
            .map_err(Into::into)
            .and_then(|runtime| runtime.block_on(work()));
        let _ = sender.send(done.map_err(|error| error.to_string()));
    });
    Ok(result.recv_timeout(Duration::from_secs(10))??)
}

/// Asserts that the terminal has ended for this write.
fn assert_ended<Written: Debug>(written: io::Result<Written>) {
    let error = written.map_err(|error| error.kind());
    assert!(matches!(error, Err(io::ErrorKind::BrokenPipe)), "{error:?}");
}

#[test]
fn a_write_that_waits_fails_once_nobody_has_the_terminal_open() -> TestResult {
    on_its_own_thread(|| async {
        let (pty, slave) = Pty::open(50, 200)?;
        // In line mode macOS drops what is too much, instead of waiting.
        let mut attributes = tcgetattr(&slave)?;
        attributes.make_raw();
        tcsetattr(&slave, OptionalActions::Now, &attributes)?;
        let mut writing = pin!(pty.write_all(&[b'x'; 70_000]));
        let written = timeout(Duration::from_millis(300), &mut writing).await;
        assert!(written.is_err(), "the write does not wait: {written:?}");

        drop(slave);

        assert_ended(writing.await);
        Ok(())
    })
}

#[test]
fn the_end_of_the_terminal_is_final_even_when_a_program_opens_it_again() -> TestResult {
    on_its_own_thread(|| async {
        let (pty, slave) = Pty::open(50, 200)?;
        let name = ttyname(&slave, Vec::new())?;
        drop(slave);
        let mut buf = [0u8; 64];
        assert_eq!(pty.read(&mut buf).await?, 0);
        assert_ended(pty.write(b"x").await);

        let _slave = std::fs::File::open(OsStr::from_bytes(name.as_bytes()))?;

        assert_eq!(pty.read(&mut buf).await?, 0);
        assert_ended(pty.write(b"x").await);
        Ok(())
    })
}

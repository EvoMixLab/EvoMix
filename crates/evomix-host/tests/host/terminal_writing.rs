//! A message and a person who write into the same terminal.

use std::time::Duration;

use evomix_host::terminal::{Ended, InputError, Screen, Terminal};
use evomix_protocol::terminal::Input;
use tempfile::NamedTempFile;
use tokio::time::{Instant, timeout};

use crate::TestResult;
use crate::support::in_time;
use crate::window::{OPTIONS, Window, arrives, keys, reader, run};

/// Claude Code turns this on: text between marks is no key.
const MARKED: &str = r"\033[?2004h";

fn shows(text: &'static str) -> impl FnMut(&Screen) -> bool + Send + 'static {
    move |screen| {
        let letters = (0..screen.columns()).filter_map(|column| screen.letter(0, column));
        let row: String = letters.map(|(letter, _)| letter).collect();
        row.contains(text)
    }
}

/// A terminal with a program that is ready and writes all that it reads to this file.
async fn start(file: &NamedTempFile) -> TestResult<(Terminal, Window, tokio::process::Child)> {
    let terminal = Terminal::new(OPTIONS);
    let (program, _) = run(&terminal, &reader(MARKED, file)).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    Ok((terminal, window, program))
}

#[tokio::test]
async fn a_message_stands_alone_and_typed_text_comes_after_it() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    window.view.input(keys("a"))?;
    let writing = in_time(terminal.take()).await?;
    assert!(!writing.has_text());
    for typed in ["b", "\r", "\x1b[A", "\x7f", "\x7f", "c"] {
        window.view.input(keys(typed))?;
    }
    assert!(writing.has_text());
    in_time(writing.bytes(b"MESSAGE".to_vec())).await??;
    window.view.input(keys("d"))?;
    in_time(writing.finish()).await??;
    window.view.input(keys("e"))?;
    arrives(file.path(), b"aMESSAGE\x1b[200~cd\x1b[201~e").await
}

#[tokio::test]
async fn a_message_has_nothing_behind_it_if_nobody_types() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let writing = in_time(terminal.take()).await?;
    in_time(writing.bytes(b"MESSAGE".to_vec())).await??;
    in_time(writing.finish()).await??;
    let last_input = terminal.watch(|screen| Some(screen.last_input())).await?;
    assert!(last_input.is_none(), "no person has done anything");
    window.view.input(keys("e"))?;
    arrives(file.path(), b"MESSAGEe").await
}

#[tokio::test]
async fn keys_go_to_a_question_and_then_wait_again() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let path = file.path().display();
    let script = format!(
        "printf '{MARKED}ready'; head -c 8 > '{path}'; printf ' back'; exec cat >> '{path}'"
    );
    let _program = run(&terminal, &script).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;

    let writing = in_time(terminal.take()).await?;
    window.view.input(keys("b"))?;
    in_time(writing.bytes(b"MESSAGE".to_vec())).await??;
    let (given, typed) = tokio::join!(in_time(writing.give_way(shows("back"))), async {
        window.view.input(keys("1"))
    });
    given??;
    typed?;
    assert!(writing.has_text(), "what was typed before the question");
    arrives(file.path(), b"MESSAGE1").await?;
    window.view.input(keys("c"))?;
    in_time(writing.finish()).await??;
    arrives(file.path(), b"MESSAGE1\x1b[200~bc\x1b[201~").await
}

#[tokio::test]
async fn keys_go_on_waiting_if_there_is_no_question() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let writing = in_time(terminal.take()).await?;
    in_time(writing.give_way(shows("ready"))).await??;
    window.view.input(keys("a"))?;
    assert!(writing.has_text());

    // Nobody waits for the end of this question any more.
    let question = writing.give_way(shows("never"));
    assert!(timeout(Duration::from_millis(1), question).await.is_err());
    window.view.input(keys("b"))?;
    drop(writing);
    arrives(file.path(), b"\x1b[200~ab\x1b[201~").await
}

#[tokio::test]
async fn a_message_that_was_given_up_is_written_whole() -> TestResult {
    let (file, folder) = (NamedTempFile::new()?, tempfile::tempdir()?);
    let begins = folder.path().join("begins");
    // A program that reads could have read everything before the message is given up.
    let waits = format!(
        "printf ready; until [ -e '{}' ]; do sleep 0.01; done",
        begins.display()
    );
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, &format!("{waits}; {}", reader("", &file))).await?;
    // Until the terminal is in raw mode, it throws away what is too long for a line.
    Window::open(&terminal).await.shows("ready").await?;
    let writing = in_time(terminal.take()).await?;
    let message = "x".repeat(200_000);
    let whole = writing.bytes(message.clone().into_bytes());
    assert!(timeout(Duration::ZERO, whole).await.is_err());
    std::fs::write(&begins, "")?;
    in_time(writing.bytes(b"end".to_vec())).await??;
    arrives(file.path(), [&message, "end"].concat().as_bytes()).await
}

/// What is on its way through the terminal itself is much less than the difference.
const NEARLY_ALL: u64 = 200_000;

#[tokio::test]
async fn every_step_waits_until_its_text_is_written() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let long = "x".repeat(300_000);
    let length = || std::fs::metadata(file.path()).map(|metadata| metadata.len());

    window.view.input(Input::Paste(long.clone()))?;
    let writing = in_time(terminal.take()).await?;
    assert!(length()? > NEARLY_ALL, "what was there before the message");
    in_time(writing.bytes(long.clone().into_bytes())).await??;
    assert!(length()? > 300_000 + NEARLY_ALL, "the message");
    window.view.input(Input::Paste(long))?;
    in_time(writing.finish()).await??;
    assert!(length()? > 600_000 + NEARLY_ALL, "what came meanwhile");
    Ok(())
}

#[tokio::test]
async fn a_program_that_knows_no_marks_gets_none() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let _program = run(&terminal, &reader("", &file)).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    let writing = in_time(terminal.take()).await?;
    window.view.input(keys("a"))?;
    in_time(writing.finish()).await??;
    arrives(file.path(), b"a").await
}

#[tokio::test]
async fn an_answer_never_stands_in_the_middle() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let path = file.path().display();
    let script = format!(
        r"printf ready; dd bs=1 count=1000 of='{path}' 2> /dev/null; printf '\033[c'; exec cat >> '{path}'"
    );
    let _program = run(&terminal, &script).await?;
    Window::open(&terminal).await.shows("ready").await?;
    let writing = in_time(terminal.take()).await?;
    let message = "x".repeat(200_000);
    in_time(writing.bytes(message.clone().into_bytes())).await??;
    arrives(file.path(), [&message, "\x1b[?6c"].concat().as_bytes()).await
}

#[tokio::test]
async fn two_messages_take_turns() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let first = in_time(terminal.take()).await?;
    let second = terminal.take();
    tokio::pin!(second);
    assert!(
        timeout(Duration::from_millis(50), &mut second)
            .await
            .is_err()
    );
    in_time(first.bytes(b"ONE".to_vec())).await??;
    window.view.input(keys("a"))?;
    in_time(first.finish()).await??;
    window.view.input(keys("b"))?;
    let second = in_time(second).await?;
    window.view.input(keys("c"))?;
    in_time(second.bytes(b"TWO".to_vec())).await??;
    in_time(second.finish()).await??;
    let expected = b"ONE\x1b[200~a\x1b[201~bTWO\x1b[200~c\x1b[201~";
    arrives(file.path(), expected).await
}

#[tokio::test]
async fn a_writing_that_is_dropped_loses_nothing() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let writing = in_time(terminal.take()).await?;
    window.view.input(keys("a"))?;
    let before = Instant::now();
    drop(writing);
    let last_input = terminal.watch(|screen| Some(screen.last_input())).await?;
    assert!(last_input >= Some(before), "the program has the letter now");
    window.view.input(keys("\r"))?;
    arrives(file.path(), b"\x1b[200~a\x1b[201~\r").await
}

#[tokio::test]
async fn half_a_second_later_the_view_says_that_text_waits() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, mut window, _program) = start(&file).await?;
    let writing = in_time(terminal.take()).await?;
    let typed = Instant::now();
    window.view.input(keys("a"))?;
    let first = window.view.after(0).await;
    assert!(!first.text_waits || typed.elapsed() >= Duration::from_millis(500));
    window.until(|window| window.frame.text_waits).await?;
    assert!(typed.elapsed() >= Duration::from_millis(500));
    in_time(writing.finish()).await??;
    window.until(|window| !window.frame.text_waits).await
}

#[tokio::test]
async fn keys_that_are_blocked_do_not_arrive() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    terminal.block(&["\x1a", "\x13"]);
    for typed in ["a", "\x1a", "b\x1ac\x13", "\x1b\x1a"] {
        window.view.input(keys(typed))?;
    }
    terminal.block(&["\x13"]);
    window.view.input(keys("\x1a\x13"))?;
    terminal.block(&[]);
    window.view.input(keys("\x13"))?;
    arrives(file.path(), b"abc\x1a\x13").await
}

#[tokio::test]
async fn an_end_wakes_everybody() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let script = "printf ready; head -c 1 > /dev/null";
    let _program = run(&terminal, script).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    let writing = in_time(terminal.take()).await?;
    window.view.input(keys("a"))?;
    let all = async {
        tokio::join!(
            terminal.watch(|_| None::<()>),
            writing.until(|_| false, Duration::from_secs(60)),
            writing.give_way(|_| false),
            writing.bytes(vec![b'x'; 200_000]),
            async {
                // The end may come first. Then this is the `take` of somebody who is late.
                let next = terminal.take().await;
                next.bytes(b"never".to_vec()).await
            },
        )
    };
    let (watched, seen, gave_way, written, next) = in_time(all).await?;
    assert!(watched.is_err() && !seen && gave_way.is_err() && written.is_err());
    assert!(next.is_err());
    assert!(!writing.has_text(), "it is gone with the program");
    assert!(writing.finish().await == Err(Ended));
    assert!(window.view.input(keys("b")) == Err(InputError::Ended));
    Ok(())
}

#[tokio::test]
async fn until_waits_no_longer_than_it_should() -> TestResult {
    let file = NamedTempFile::new()?;
    let (terminal, window, _program) = start(&file).await?;
    let writing = in_time(terminal.take()).await?;
    assert!(
        writing.until(shows("ready"), Duration::ZERO).await,
        "it looks at once"
    );
    assert!(
        !writing
            .until(shows("never"), Duration::from_millis(20))
            .await
    );

    // A text that does not fit says so, and changes nothing.
    let long = Input::Paste("x".repeat((1 << 20) + 1));
    assert!(window.view.input(long) == Err(InputError::Full));
    assert!(!writing.has_text());
    Ok(())
}

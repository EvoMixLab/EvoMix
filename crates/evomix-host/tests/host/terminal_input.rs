//! What a person types and pastes, on its way to the program.

use std::time::Duration;

use evomix_host::Process;
use evomix_host::terminal::{InputError, Screen, Terminal};
use evomix_protocol::terminal::{Button, Input, MouseAction};
use tempfile::NamedTempFile;
use tokio::time::{Instant, sleep};

use crate::TestResult;
use crate::support::in_time;
use crate::terminal::agent;
use crate::window::{OPTIONS, Window, arrives, keys, mouse, reader, run};

#[tokio::test]
async fn what_a_person_does_arrives_in_its_order() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let script = reader(r"\033[?2004h\033[?1000h\033[?1006h", &file);
    let _program = run(&terminal, &script).await?;
    let mut window = Window::open(&terminal).await;
    window.until(|window| window.frame.wants.mouse).await?;
    let inputs = [
        keys("a\x1b[A"),
        Input::LineBreak,
        Input::Paste("b\r\nc".to_owned()),
        mouse(MouseAction::Press(Button::Left)),
        keys("d"),
    ];
    for input in inputs {
        window.view.input(input)?;
    }
    let expected = b"a\x1b[A\n\x1b[200~b\nc\x1b[201~\x1b[<0;1;1Md";
    arrives(file.path(), expected).await
}

#[tokio::test]
async fn only_what_a_person_does_on_purpose_is_the_last_input() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, "exec sleep 60").await?;
    let view = terminal.open();
    let last_input = async || {
        let last = |screen: &Screen| Some(screen.last_input());
        TestResult::Ok(in_time(terminal.watch(last)).await??)
    };
    let looks = [
        MouseAction::Wheel { lines: 1 },
        MouseAction::Move(Some(Button::Left)),
        MouseAction::Release(Button::Left),
    ];
    for action in looks {
        view.input(mouse(action))?;
    }
    assert!(last_input().await?.is_none());
    let works = [
        keys("a"),
        Input::LineBreak,
        Input::Paste("b".to_owned()),
        mouse(MouseAction::Press(Button::Left)),
    ];
    for (index, input) in works.into_iter().enumerate() {
        let before = Instant::now();
        view.input(input)?;
        assert!(last_input().await? >= Some(before), "case {index}");
    }
    Ok(())
}

#[tokio::test]
async fn a_large_paste_arrives_whole_while_the_program_prints() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let script = format!("stty raw -echo; yes & {}", reader(r"\033[?2004h", &file));
    // The watcher also ends `yes`, even if this test fails.
    let (process, streams) = Process::start_terminal(&agent(&script), 24, 80).await?;
    terminal.run(streams.master);
    let mut window = Window::open(&terminal).await;
    window
        .until(|window| window.frame.wants.marked_paste)
        .await?;
    let text = "0123456789".repeat(90_000);
    window.view.input(Input::Paste(text.clone()))?;
    for _ in 0..3 {
        window.next().await?;
    }
    let expected = ["\x1b[200~", &text, "\x1b[201~"].concat();
    arrives(file.path(), expected.as_bytes()).await?;
    window.next().await?;
    window.view.input(Input::Paste(text))?;
    in_time(process.stop()).await??;
    Ok(())
}

#[tokio::test]
async fn more_than_1_mb_is_refused_and_changes_nothing() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let _program = run(&terminal, &reader("", &file)).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    // Nothing would be left of the second text, but cleaning 100 MB takes seconds.
    for letter in ["x", "\x07"] {
        let paste = Input::Paste(letter.repeat((1 << 20) + 1));
        assert!(window.view.input(paste) == Err(InputError::Full));
    }
    let last = in_time(terminal.watch(|screen| Some(screen.last_input()))).await??;
    assert!(last.is_none(), "nothing has happened");
    window.view.input(keys("a"))?;
    arrives(file.path(), b"a").await
}

#[tokio::test]
async fn an_end_in_the_middle_of_a_paste_shows_the_last_words() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let mut window = Window::open(&terminal).await;
    for round in 0..10 {
        let script = format!("printf 'ready {round}'; head -c 1 > /dev/null; printf ', bye'");
        let _program = run(&terminal, &script).await?;
        window.shows(&format!("ready {round}")).await?;
        window.view.input(Input::Paste("x".repeat(900_000)))?;
        window.until(|window| window.frame.ended).await?;
        assert!(window.rows()[0] == format!("ready {round}, bye"));
    }

    let file = NamedTempFile::new()?;
    let _program = run(&terminal, &reader("", &file)).await?;
    window.shows("ready").await?;
    window.view.input(keys("a"))?;
    arrives(file.path(), b"a").await
}

#[tokio::test]
async fn a_program_that_asks_without_reading_blocks_nothing() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let asks = r#"yes "$(printf '\033[c')" | head -c 200000; printf '\033[H\033[2J'"#;
    let _program = run(&terminal, &format!("{asks}; {}", reader("", &file))).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    // The first key goes in between the answers, and the second one after all of them.
    window.view.input(keys("x"))?;
    window.view.input(keys("y"))?;
    let all = async {
        loop {
            let got = std::fs::read(file.path())?;
            if got.ends_with(b"y") {
                return TestResult::Ok(got);
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    let got = String::from_utf8(in_time(all).await??)?;
    let answers = got.replacen(['x', 'y'], "", 2);
    assert!(answers.replace("\x1b[?6c", "").is_empty(), "all are whole");
    // It has asked 50,000 times. What the system holds back comes on top of the 4 KiB.
    assert!(answers.len() < 50_000, "{} bytes", answers.len());
    Ok(())
}

#[tokio::test]
async fn the_program_hears_whether_the_app_is_dark() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let file = NamedTempFile::new()?;
    let asks = format!(
        r"printf '\033]11;?\007'; exec cat > '{}'",
        file.path().display()
    );
    let waits = format!("printf ready; head -c 1 > /dev/null; {asks}");
    let _first = run(&terminal, &waits).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    terminal.set_dark(true);
    window.view.input(keys("x"))?;
    let black = b"\x1b]11;rgb:0000/0000/0000\x07";
    arrives(file.path(), black).await?;

    std::fs::write(file.path(), "")?;
    let _second = run(&terminal, &asks).await?;
    arrives(file.path(), black).await
}

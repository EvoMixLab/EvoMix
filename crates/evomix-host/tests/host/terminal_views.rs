//! What the views of a terminal show of its programs.

use std::time::Duration;

use evomix_host::Process;
use evomix_host::terminal::{
    BlockedBy, Ended, InputError, Options, Reported, ReportedState, Screen, Terminal,
};
use evomix_protocol::terminal::{Button, MouseAction};
use tokio::time::{Instant, timeout};

use crate::TestResult;
use crate::support::in_time;
use crate::terminal::agent;
use crate::window::{OPTIONS, Window, keys, mouse, run, text};

/// A script that writes numbered lines and then `ready`.
fn lines(count: u32) -> String {
    let program = format!(r#"BEGIN {{ for (n = 1; n <= {count}; n++) printf "line %d\r\n", n; }}"#);
    format!("awk '{program}'; printf ready; exec sleep 60")
}

fn row_of(screen: &Screen, row: i32) -> String {
    let letters = (0..screen.columns()).filter_map(|column| screen.letter(row, column));
    let row: String = letters.map(|(letter, _)| letter).collect();
    row.trim_end().to_owned()
}

#[tokio::test]
async fn a_view_that_opens_late_sees_the_screen() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, r"printf 'hello\r\nyou'; exec sleep 60").await?;
    Window::open(&terminal).await.shows("you").await?;

    let late = Window::open(&terminal).await;
    assert!(late.rows()[..3] == ["hello", "you", ""]);
    assert!(!late.frame.ended);
    Ok(())
}

#[tokio::test]
async fn frames_come_at_most_every_16_ms() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, "exec yes").await?;
    let mut window = Window::open(&terminal).await;
    window.shows("y").await?;
    let (started, mut frames) = (Instant::now(), 0);
    while frames < 2 || started.elapsed() < Duration::from_millis(500) {
        window.next().await?;
        frames += 1;
    }
    let most = started.elapsed().as_millis() / 16 + 1;
    assert!(frames <= most, "{frames} frames, but at most {most}");
    Ok(())
}

#[tokio::test]
async fn a_view_that_does_not_ask_gets_one_frame_later() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let mut window = Window::open(&terminal).await;
    let _program = run(&terminal, &lines(10_000)).await?;
    let is_ready = |screen: &Screen| (row_of(screen, 23) == "ready").then_some(());
    in_time(terminal.watch(is_ready)).await??;

    window.next().await?;
    let rows = window.rows();
    assert!(rows[0] == "line 9978" && rows[22] == "line 10000" && rows[23] == "ready");
    let next = window.view.after(window.frame.revision);
    let next = timeout(Duration::from_millis(100), next).await;
    assert!(next.is_err(), "there is nothing more");
    Ok(())
}

#[tokio::test]
async fn lines_above_are_read_by_their_numbers() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, &lines(3000)).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    let kept = window.frame.above.clone();
    assert!(kept.end - kept.start == 1000);

    let lines = window.view.above(0..u64::MAX);
    assert!(lines.iter().map(|(number, _)| *number).eq(kept.clone()));
    // 23 of the 3,000 lines are still on the screen.
    let expected = (1978..=2977).map(|number| format!("line {number}"));
    assert!(lines.iter().map(|(_, line)| text(line)).eq(expected));

    let some = window.view.above(kept.start - 5..kept.start + 2);
    assert!(some == lines[..2], "those that are gone are missing");
    assert!(window.view.above(0..kept.start).is_empty());
    assert!(window.view.above(kept.end..u64::MAX).is_empty());
    Ok(())
}

#[tokio::test]
async fn the_program_hears_about_new_sizes_but_not_about_each_of_many() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let script = "trap 'stty size' WINCH; echo ready; while :; do sleep 0.02; done";
    let (process, streams) = Process::start_terminal(&agent(script), 24, 80).await?;
    terminal.run(streams.master);
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;

    window.view.resize(120, 40);
    window.shows("40 120").await?;
    window.has_size(120, 40).await?;
    for columns in (110..120).rev() {
        window.view.resize(columns, 40);
    }
    assert!(terminal.size() == (110, 40), "the next program gets it");
    window.shows("40 110").await?;
    let heard = window.rows();
    let heard = heard.iter().filter(|row| row.starts_with("40 1")).count();
    assert!(heard < 5, "the program heard about {heard} of 11 sizes");
    in_time(process.stop()).await??;
    Ok(())
}

#[tokio::test]
async fn the_view_that_is_used_decides_about_the_size() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, "exec sleep 60").await?;
    let mut first = Window::open(&terminal).await;
    let second = terminal.open();
    first.view.resize(100, 30);
    second.resize(60, 20);
    first.has_size(60, 20).await?;

    for looks in [MouseAction::Wheel { lines: 1 }, MouseAction::Move(None)] {
        first.view.input(mouse(looks))?;
        assert!(terminal.size() == (60, 20), "looking changes nothing");
    }
    first.view.input(keys("a"))?;
    first.has_size(100, 30).await?;
    second.input(mouse(MouseAction::Press(Button::Left)))?;
    first.has_size(60, 20).await
}

#[tokio::test]
async fn sizes_outside_the_limits_are_brought_inside() -> TestResult {
    let terminal = Terminal::new(Options {
        columns: 1,
        rows: 1,
        ..OPTIONS
    });
    assert!(terminal.size() == (20, 5));
    let mut window = Window::open(&terminal).await;
    window.has_size(20, 5).await?;
    let _program = run(&terminal, "printf ready; exec sleep 60").await?;
    window.view.resize(u16::MAX, u16::MAX);
    window.has_size(1000, 500).await
}

#[tokio::test]
async fn reports_arrive() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let report = |body: &str| format!(r"\033]7501;{body}\007");
    let started = Instant::now();
    let asks = [
        report("?"),
        report("state=idle"),
        report("state=blocked:kind=permission"),
    ];
    let script = format!("printf '{}'; exec sleep 60", asks.concat());
    let (_first, mut reported) = run(&terminal, &script).await?;
    assert!(*reported.borrow() == Reported::default());
    let blocked = ReportedState::Blocked(Some(BlockedBy::Permission));
    let is_last = |state| move |now: &Reported| now.last.is_some_and(|(last, _)| last == state);
    let now = in_time(reported.wait_for(is_last(blocked))).await??.clone();
    assert!(now.was_asked && now.was_idle);
    assert!((now.working, now.done) == (0, 0));
    assert!(
        now.last
            .is_some_and(|(_, at)| (started..=Instant::now()).contains(&at))
    );

    // One read can have all three.
    let turns = ["working", "done", "working"].map(|state| report(&format!("state={state}")));
    let script = format!("printf '{}'; exec sleep 60", turns.concat());
    let (second, mut reported) = run(&terminal, &script).await?;
    let now = in_time(reported.wait_for(|now| now.working == 2))
        .await??
        .clone();
    assert!(now.done == 1 && is_last(ReportedState::Working)(&now));
    assert!(!now.was_asked && !now.was_idle, "this is another program");

    drop(second);
    assert!(in_time(reported.changed()).await?.is_err(), "the end");
    Ok(())
}

#[tokio::test]
async fn the_last_screen_stays_until_the_next_program() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let mut window = Window::open(&terminal).await;
    assert!(window.frame.ended, "nothing runs yet");
    assert!(window.view.input(keys("a")) == Err(InputError::Ended));

    let _first = run(&terminal, r"printf '\033[?2026hlast words'").await?;
    window.shows("last words").await?;
    window.until(|window| window.frame.ended).await?;
    assert!(window.view.input(keys("a")) == Err(InputError::Ended));
    assert!(in_time(terminal.watch(|_| Some(()))).await? == Err(Ended));
    window.view.resize(90, 20);

    let _second = run(&terminal, "printf new; exec sleep 60").await?;
    window.shows("new").await?;
    assert!(!window.frame.ended);
    window.has_size(90, 20).await?;
    assert!(window.rows()[1..].iter().all(String::is_empty));
    Ok(())
}

#[tokio::test]
async fn a_second_program_takes_the_place_of_the_first() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let script = lines(100).replace("sleep 60", "cat");
    let (mut first, mut reported) = run(&terminal, &script).await?;
    let mut window = Window::open(&terminal).await;
    window.shows("ready").await?;
    let before = window.frame.above.clone();
    assert!(window.view.above(before.clone()).len() == 77);
    let waiting = terminal.watch(|screen| (row_of(screen, 0) == "never").then_some(()));
    let waiting = async { in_time(waiting).await };

    let second = async {
        let second = run(&terminal, &lines(100)).await?;
        // Its terminal is closed.
        in_time(first.wait()).await??;
        assert!(in_time(reported.changed()).await?.is_err());
        TestResult::Ok(second)
    };
    let (waited, second) = tokio::join!(waiting, second);
    assert!(waited? == Err(Ended), "the program that it watched is gone");
    let _second = second?;

    // This view has slept since before the end of the first program.
    window.next().await?;
    assert!(window.frame.above.start >= before.end);
    assert!(window.view.above(before).is_empty(), "other lines");
    window.shows("ready").await?;
    assert!(window.view.above(0..u64::MAX).len() == 77);
    Ok(())
}

#[tokio::test]
async fn watch_sees_no_half_screen() -> TestResult {
    let script = r"printf '\033[?2026hhalf'; sleep 0.05; printf ' whole\033[?2026l'; exec sleep 60";
    loop {
        let terminal = Terminal::new(OPTIONS);
        let started = Instant::now();
        let _program = run(&terminal, script).await?;
        let first = |screen: &Screen| Some(row_of(screen, 0)).filter(|row| !row.is_empty());
        let seen = in_time(terminal.watch(first)).await??;
        if seen == "half whole" {
            return Ok(());
        }
        // After 150 ms the terminal does not wait any more, and a busy computer can take that long.
        assert!(started.elapsed() > Duration::from_millis(150));
    }
}

#[tokio::test]
async fn a_marked_screen_without_an_end_is_shown() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal, r"printf '\033[?2026hhalf'; exec sleep 60").await?;
    Window::open(&terminal).await.shows("half").await
}

#[tokio::test]
async fn a_program_goes_on_without_anybody_who_looks() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let (mut program, _) = run(&terminal, "yes | head -c 1000000; exit 7").await?;
    drop(terminal);
    assert!(in_time(program.wait()).await??.code() == Some(7));
    Ok(())
}

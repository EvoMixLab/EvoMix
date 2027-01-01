//! Tests of what the tests with real programs cannot do: times, a crash of the emulator, and the
//! numbers of lines.

use std::future::{Future, ready};
use std::os::fd::OwnedFd;
use std::pin::pin;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use evomix_protocol::terminal::{Frame, Input};
use rustix::io::write;
use rustix::termios::{OptionalActions, tcgetattr, tcgetwinsize, tcsetattr};
use tokio::process::Command;
use tokio::select;
use tokio::task::yield_now;
use tokio::time::{advance, sleep, timeout};

use super::frames::microseconds;
use super::program::{Running, Task};
use super::{InputError, Options, Screen, Terminal, View};
use crate::pty::Pty;

mod writing;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const OPTIONS: Options = Options {
    columns: 40,
    rows: 5,
    lines_above: 100,
    line_break: "\r",
};
const SIX_LINES: &[u8] = b"1\r\n2\r\n3\r\n4\r\n5\r\n6";
/// The emulator crashes with this, if it has the keyboard mode of kitty.
const CRASH: &[u8] = b"\x1b[>1u";

fn rows(frame: &Frame) -> Vec<String> {
    let rows = frame.changed.iter().map(|(_, line)| &line.runs);
    rows.map(|runs| runs.iter().map(|run| run.text.as_str()).collect())
        .collect()
}

/// What this gives without waiting for anything.
async fn at_once<T>(work: impl Future<Output = T>) -> Option<T> {
    select! {
        biased;
        result = work => Some(result),
        () = ready(()) => None,
    }
}

/// A program that does nothing, not even show keys. The terminal ends with the other end, which
/// this returns.
fn run(terminal: &Terminal) -> TestResult<OwnedFd> {
    let (pty, slave) = Pty::open(5, 40)?;
    let mut modes = tcgetattr(&slave)?;
    modes.make_raw();
    tcsetattr(&slave, OptionalActions::Now, &modes)?;
    terminal.run(pty);
    Ok(slave)
}

/// Lets the program that runs print something.
fn print(terminal: &Terminal, output: &[u8]) -> TestResult {
    let read = terminal.shared.state().running()?.read(output);
    read.map_err(|_| "the emulator has crashed")?;
    terminal.shared.changed();
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_change_comes_at_once_and_the_next_one_16_ms_later() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let view = terminal.open();
    let first = view.after(0).await;
    advance(Duration::from_millis(17)).await;

    print(&terminal, b"a")?;
    let second = at_once(view.after(first.revision)).await;
    let second = second.ok_or("the first change has to wait")?;
    assert!(rows(&second) == ["a"]);
    print(&terminal, b"b")?;
    advance(Duration::from_millis(15)).await;
    assert!(at_once(view.after(second.revision)).await.is_none());
    advance(Duration::from_millis(2)).await;
    let third = at_once(view.after(second.revision)).await;
    assert!(third.is_some_and(|third| rows(&third) == ["ab"]));
    assert!(at_once(view.after(0)).await.is_some(), "this never waits");
    Ok(())
}

#[test]
fn a_click_counts_for_the_size_also_while_nothing_runs() {
    let terminal = Terminal::new(OPTIONS);
    let (one, other) = (terminal.open(), terminal.open());
    one.resize(100, 30);
    other.resize(60, 20);
    assert!(one.input(Input::Keys("x".to_owned())) == Err(InputError::Ended));
    assert_eq!(terminal.size(), (100, 30));
}

#[tokio::test]
async fn a_program_begins_with_the_size_that_was_asked_for_last() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let view = terminal.open();
    view.resize(100, 30);
    view.resize(90, 20);
    let slave = run(&terminal)?;
    let size = tcgetwinsize(&slave)?;
    assert_eq!((size.ws_col, size.ws_row), (90, 20));
    let frame = view.after(0).await;
    assert_eq!((frame.columns, frame.rows), (90, 20));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_program_hears_the_first_and_the_last_size_of_a_dragged_window() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let slave = run(&terminal)?;
    let view = terminal.open();
    let columns = || tcgetwinsize(&slave).map(|size| size.ws_col);
    for asked in (110..=120).rev() {
        view.resize(asked, 40);
        sleep(Duration::from_millis(10)).await;
        assert_eq!(columns()?, 120, "after somebody has asked for {asked}");
    }
    sleep(Duration::from_millis(80)).await;
    assert_eq!(columns()?, 120, "another one may follow");
    sleep(Duration::from_millis(20)).await;
    assert_eq!(columns()?, 110);
    Ok(())
}

/// The task of a new program, which this does not start.
fn task(terminal: &Terminal) -> TestResult<(Task, OwnedFd)> {
    let (pty, slave) = Pty::open(5, 40)?;
    let mut state = terminal.shared.state();
    let running = state.begin(Screen::new(40, 5, 0));
    let task = Task::new(Arc::clone(&terminal.shared), pty, running);
    Ok((task, slave))
}

#[tokio::test]
async fn a_program_that_prints_without_a_pause_holds_up_nothing_else() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let (task, slave) = task(&terminal)?;
    let printing = thread::spawn(move || while write(&slave, &[b'y'; 1024]).is_ok() {});
    {
        let mut work = pin!(task.run());
        let mut drawn = 0;
        while drawn < 500 {
            assert!(at_once(work.as_mut()).await.is_none(), "it goes on");
            let before = drawn;
            drawn = terminal.shared.state().running()?.screen.drawn();
            assert!(drawn <= before + 1, "{} reads in a row", drawn - before);
            yield_now().await;
        }
    }
    let running = terminal.shared.state().running().is_ok();
    assert!(!running, "a task that is stopped closes the terminal");
    printing.join().map_err(|_| "the thread has failed")?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_marked_screen_that_is_finished_counts_although_its_time_is_up() -> TestResult {
    // Without an order, it would be left to chance what counts first.
    for _ in 0..20 {
        let terminal = Terminal::new(OPTIONS);
        let (task, slave) = task(&terminal)?;
        let mut reading = pin!(task.read());
        write(&slave, b"\x1b[?2026hhalf")?;
        let begins = |running: &mut Running| running.screen.deadline().is_some();
        while !terminal.shared.state().running().is_ok_and(begins) {
            assert!(at_once(reading.as_mut()).await.is_none(), "it goes on");
            yield_now().await;
        }
        assert!(at_once(reading.as_mut()).await.is_none(), "it waits");

        write(&slave, b" and whole\x1b[?2026l")?;
        task.pty.has_output().await?;
        advance(Duration::from_secs(1)).await;
        assert!(at_once(reading.as_mut()).await.is_none(), "it goes on");
        assert!(rows(&terminal.open().after(0).await)[0] == "half and whole");
    }
    Ok(())
}

#[tokio::test]
async fn an_earlier_program_does_not_take_the_new_size_away() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let (_first, _second) = (task(&terminal)?, task(&terminal)?);
    terminal.open().resize(90, 20);
    assert!(terminal.shared.state().time_has_come(1).is_err());
    let size = terminal.shared.state().time_has_come(2);
    assert!(size.is_ok_and(|size| size == Some((90, 20))));
    Ok(())
}

/// Whether this listens for changes while nobody can look at the screen, because the test holds the
/// lock. What changed between its look and that moment, it would miss.
async fn listens_before_it_looks<T>(
    terminal: &Terminal,
    work: impl Future<Output = T> + Send + 'static,
) -> bool
where
    T: Send + 'static,
{
    let state = terminal.shared.state();
    let work = tokio::spawn(work);
    let end = Instant::now() + Duration::from_secs(10);
    while terminal.shared.listeners() == 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(1));
    }
    let listens = terminal.shared.listeners() > 0;
    drop(state);
    work.abort();
    let _ = work.await;
    listens
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn nobody_misses_a_change_that_comes_while_they_look() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    // The task of a program could wait for the lock, and the only worker with it.
    let _not_started = task(&terminal)?;
    let view = terminal.open();
    let known = view.after(0).await.revision;
    let next = async move { view.after(known).await };
    assert!(listens_before_it_looks(&terminal, next).await, "a view");

    let writing = terminal.take().await;
    let until = async move { writing.until(|_| false, Duration::MAX).await };
    assert!(listens_before_it_looks(&terminal, until).await, "`until`");
    let writing = terminal.take().await;
    let give_way = async move { writing.give_way(|_| false).await };
    let listens = listens_before_it_looks(&terminal, give_way).await;
    assert!(listens, "`give_way`");
    Ok(())
}

#[test]
fn a_key_does_not_bring_back_the_size_before_a_new_one() {
    let terminal = Terminal::new(OPTIONS);
    let view = terminal.open();
    for columns in 100..120 {
        let state = terminal.shared.state();
        thread::scope(|scope| {
            scope.spawn(|| view.resize(columns, 30));
            thread::sleep(Duration::from_millis(5));
            scope.spawn(|| view.input(Input::Keys("x".to_owned())));
            thread::sleep(Duration::from_millis(5));
            drop(state);
        });
        assert_eq!(terminal.size(), (columns, 30));
    }
}

#[tokio::test]
async fn the_last_words_of_a_program_count_also_while_a_key_waits() -> TestResult {
    // It is left to chance whether the task reads or writes first.
    for round in 0..20 {
        let terminal = Terminal::new(OPTIONS);
        let (task, slave) = task(&terminal)?;
        let view = terminal.open();
        view.input(Input::Keys("x".to_owned()))?;
        // macOS can wait with the end until somebody has read all.
        let ending = thread::spawn(move || write(&slave, b"last words").map(|_| drop(slave)));
        sleep(Duration::from_millis(5)).await;
        timeout(Duration::from_secs(60), task.run()).await?;
        let frame = view.after(0).await;
        // The terminal itself shows the key as well.
        assert!(rows(&frame)[0].contains("last words"), "round {round}");
        assert!(frame.ended);
        ending.join().map_err(|_| "the thread has failed")??;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn nobody_who_looks_at_the_reports_holds_up_the_terminal() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let (pty, slave) = Pty::open(5, 40)?;
    let reported = terminal.run(pty);
    let (tell, hears) = mpsc::channel();
    let asking = thread::spawn(move || {
        let is_empty = |running: &mut Running| running.screen.drawn() == 0;
        while terminal.shared.state().running().is_ok_and(is_empty) {
            thread::sleep(Duration::from_millis(1));
        }
        tell.send(())
    });
    let look = reported.borrow();
    write(&slave, b"\x1b]7501;state=idle\x07")?;
    let heard = hears.recv_timeout(Duration::from_secs(10));
    drop(look);
    asking.join().map_err(|_| "the thread has failed")??;
    assert!(heard.is_ok(), "the terminal waited for the one who looks");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_view_that_waits_hears_about_a_new_program() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let view = terminal.open();
    let last = view.after(0).await;
    let next = timeout(Duration::from_secs(60), view.after(last.revision));
    let (next, program) = tokio::join!(next, async {
        sleep(Duration::from_secs(1)).await;
        run(&terminal)
    });
    let _program = program?;
    assert!(last.ended && !next?.ended);
    Ok(())
}

#[tokio::test]
async fn a_view_that_waits_hears_about_the_end() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let program = run(&terminal)?;
    let view = terminal.open();
    let last = view.after(0).await;
    let next = timeout(Duration::from_secs(60), view.after(last.revision));
    let (next, ()) = tokio::join!(next, async {
        sleep(Duration::from_millis(50)).await;
        drop(program);
    });
    assert!(!last.ended && next?.ended);
    Ok(())
}

/// Waits until the view shows this in its first row.
async fn shows(view: &View, text: &str) -> TestResult<Frame> {
    let shown = async {
        let mut frame = view.after(0).await;
        while rows(&frame)[0] != text {
            let newer = view.after(frame.revision).await;
            frame.update(newer);
        }
        frame
    };
    Ok(timeout(Duration::from_secs(60), shown).await?)
}

#[tokio::test]
async fn a_crash_of_the_emulator_ends_the_program() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let view = terminal.open();
    let (pty, slave) = Pty::open(5, 40)?;
    terminal.start(pty, Screen::with_kitty_keyboard);
    let script = r#"stty raw -echo; printf 'last words'; head -c 1 > /dev/null;
        yes "$(printf '\033[>1u')" | head -n 5000 | tr -d '\n'; cat > /dev/null"#;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).kill_on_drop(true);
    command.stdin(slave.try_clone()?).stdout(slave);
    let mut program = command.spawn()?;
    drop(command);
    let mut frame = shows(&view, "last words").await?;
    assert!(!terminal.has_crashed());

    view.input(Input::Keys("x".to_owned()))?;
    timeout(Duration::from_secs(60), program.wait()).await??;
    while !frame.ended {
        frame.update(view.after(frame.revision).await);
    }
    assert!(terminal.has_crashed());
    assert!(rows(&frame)[0] == "last words", "the last screen stays");
    let input = view.input(Input::Keys("x".to_owned()));
    assert!(input == Err(InputError::Ended));
    Ok(())
}

#[tokio::test]
async fn a_crash_does_not_bring_back_the_screen_of_the_program_before() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let view = terminal.open();
    let _first = run(&terminal)?;
    print(&terminal, b"one")?;
    assert!(rows(&view.after(0).await)[0] == "one");

    let (pty, _second) = Pty::open(5, 40)?;
    terminal.start(pty, Screen::with_kitty_keyboard);
    assert!(print(&terminal, &CRASH.repeat(5000)).is_err());
    terminal.shared.state().finish();
    let frame = view.after(0).await;
    assert!(frame.ended && terminal.has_crashed());
    assert!(rows(&frame).iter().all(String::is_empty));

    let _third = run(&terminal)?;
    assert!(!terminal.has_crashed(), "this is another emulator");
    Ok(())
}

#[tokio::test]
async fn the_numbers_of_the_lines_begin_with_the_time() -> TestResult {
    let started = microseconds();
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    print(&terminal, SIX_LINES)?;
    let above = terminal.open().after(0).await.above;
    assert!(above.start >= started && above.end == above.start + 1);
    Ok(())
}

#[tokio::test]
async fn no_two_programs_give_their_lines_the_same_numbers() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    // A program can write more than a line in each microsecond.
    let mut last = u64::MAX / 2;
    terminal.shared.state().next_line = last;
    let mut programs = Vec::new();
    for ending in ["", "\x1b[?1049h", "\x1b[?2026h\r\n\r\n", ""] {
        programs.push(run(&terminal)?);
        print(&terminal, SIX_LINES)?;
        let above = terminal.open().after(0).await.above;
        let count = programs.len();
        assert!(above.start >= last, "program {count} uses old numbers");
        assert!(above.end == above.start + 1 && above.end < last + 10);
        print(&terminal, ending.as_bytes())?;
        last = above.end;
    }
    Ok(())
}

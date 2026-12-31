//! Quitting, a closed window, and the keyboard.

use std::io;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use nsh_testing::Headless;

use crate::TestResult;
use crate::new_session::choose_folder;
use crate::world::{PATIENCE, Patient, World};

const COMPOSER: &str = "label:Message Codex";
const STOP_AND_QUIT: &str = "role:button[Stop and Quit]";

/// Opens the session that began with this text.
fn open(app: &mut Headless, session: &str) -> TestResult {
    let line = format!("role:treeitem[/^{session}, /]");
    app.expect(&line)?;
    app.press(&line)?;
    app.expect(COMPOSER)?;
    Ok(())
}

fn send(app: &mut Headless, text: &str) -> TestResult {
    app.type_text(COMPOSER, text)?;
    app.press_key("enter")?;
    Ok(())
}

fn wait_until(
    app: &mut Headless,
    failure: &'static str,
    is_so: impl Fn(&mut Headless) -> TestResult<bool>,
) -> TestResult {
    let begin = Instant::now();
    while !is_so(app)? {
        if begin.elapsed() > PATIENCE {
            return Err(failure.into());
        }
        app.wait(Duration::from_millis(50))?;
    }
    Ok(())
}

fn wait_for_the_end(app: &mut Headless) -> TestResult {
    wait_until(app, "the app does not quit", |app| Ok(app.quit()))
}

fn is_running(process: &str) -> io::Result<bool> {
    let mut kill = Command::new("kill");
    let status = kill.args(["-0", process]).stderr(Stdio::null()).status()?;
    Ok(status.success())
}

#[test]
fn quitting_asks_while_agents_work() -> TestResult {
    let world = World::new(&[])?;
    let sessions = ["say one", "say two"];
    for session in sessions {
        world.work_before(session)?;
    }
    let mut app = world.start()?;

    open(&mut app, "say one")?;
    send(&mut app, "wait")?;
    app.expect("text:Working…")?;
    app.quit_request()?;
    app.expect("role:dialog[An agent is still working]")?;
    app.press("role:button[Cancel]")?;
    app.wait_for_gone(STOP_AND_QUIT, PATIENCE)?;
    assert!(!app.quit());

    open(&mut app, "say two")?;
    send(&mut app, "wait")?;
    app.expect("text:Working…")?;
    app.quit_request()?;
    app.expect("role:dialog[Two agents are still working]")?;
    app.press(STOP_AND_QUIT)?;
    wait_for_the_end(&mut app)?;
    drop(app);

    let mut next = world.start()?;
    for session in sessions {
        next.expect(&format!("role:treeitem[/^{session}, Stopped · /]"))?;
    }
    Ok(())
}

#[test]
fn quitting_does_not_ask_when_no_agent_works() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say one")?;
    let mut app = world.start()?;
    open(&mut app, "say one")?;
    send(&mut app, "say two")?;
    app.expect("text:two")?;
    app.expect("role:treeitem[/^say one, Finished · /]")?;
    let agent = world.last_agent()?;
    assert!(is_running(&agent)?);

    app.quit_request()?;
    wait_for_the_end(&mut app)?;

    assert!(!is_running(&agent)?);
    Ok(())
}

#[test]
fn text_from_right_before_quitting_is_kept() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say one")?;
    let mut app = world.start()?;
    open(&mut app, "say one")?;
    app.type_text(COMPOSER, "half a thought")?;

    app.quit_request()?;
    wait_for_the_end(&mut app)?;
    drop(app);
    let mut next = world.start()?;
    open(&mut next, "say one")?;

    let text = next.screen().input_text(COMPOSER)?;
    assert_eq!(text, Some("half a thought"));
    Ok(())
}

#[test]
fn a_closed_window_ends_nothing() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say one")?;
    let mut app = world.start()?;
    open(&mut app, "say one")?;
    send(&mut app, "think")?;
    app.expect("text:Working…")?;

    app.press_window_close("main")?;
    assert_eq!(app.window_ids()?, Vec::<String>::new());
    // It takes a second for the thought.
    wait_until(&mut app, "the thought does not come", |_| {
        Ok(world.known()?.ends_with("[\"think\"]\n"))
    })?;
    assert!(!app.quit());
    app.reopen()?;

    app.expect("text:ok")?;
    Ok(())
}

#[test]
fn a_question_opens_the_window_again() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say one")?;
    let mut app = world.start()?;
    open(&mut app, "say one")?;
    send(&mut app, "wait")?;
    app.expect("text:Working…")?;

    for _ in 0..2 {
        app.press_window_close("main")?;
        app.quit_request()?;
        app.expect(STOP_AND_QUIT)?;
    }
    // Cancel has the focus.
    app.press_key("tab")?;
    app.press_key("enter")?;

    wait_for_the_end(&mut app)
}

#[test]
fn everything_works_from_the_keyboard() -> TestResult {
    let world = World::new(&[])?;
    let mut app = world.start()?;
    choose_folder(&mut app, &world)?;
    app.press("role:button[Server]")?;

    app.press_key("cmd+n")?;
    for letter in ["w", "a", "i", "t"] {
        app.press_char(letter)?;
    }
    app.press_key("enter")?;
    app.expect("role:button[Trust and Start]")?;
    app.press_key("tab")?;
    app.press_key("enter")?;
    app.expect("text:Working…")?;
    app.press_key("cmd+.")?;
    app.expect("role:treeitem[/^wait, Stopped · /]")?;
    app.press_key("cmd+n")?;
    for letter in ["b", "e"] {
        app.press_char(letter)?;
    }
    app.press_key("enter")?;
    app.expect("role:treeitem[/^be, Finished · /]")?;

    // The newest session is the first one.
    app.press("role:treeitem[/^be, /]")?;
    app.press_key("down")?;
    assert!(app.screen().selected("role:treeitem[/^wait, /]")?);
    app.press_key("up")?;
    assert!(app.screen().selected("role:treeitem[/^be, /]")?);
    Ok(())
}

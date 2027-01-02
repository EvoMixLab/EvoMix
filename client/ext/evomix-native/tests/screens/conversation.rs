//! What an agent does, as a person sees it, and how they go on with it.

use std::fs;
use std::os::unix::fs::symlink;

use nsh_core::{Command, Point, Points};
use nsh_testing::Headless;

use crate::TestResult;
use crate::world::{PATIENCE, Patient, World};

pub const COMPOSER: &str = "label:Message Codex";
const SEND: &str = "role:button[Send]";
const SEND_AGAIN: &str = "role:button[Send Again]";
const STOP: &str = "role:button[Stop]";
const LIST: &str = "id:conversation";
const TO_END: &str = "role:button[Go to the End]";

/// The app with the session that began with this text.
pub fn open(world: &World, text: &str) -> TestResult<Headless> {
    let mut app = world.start()?;
    let line = format!("role:treeitem[/^{text}, /]");
    app.expect(&line)?;
    app.press(&line)?;
    app.expect(COMPOSER)?;
    Ok(app)
}

/// Waits for the button, which stays disabled until the host has answered the last send.
fn send(app: &mut Headless, text: &str) -> TestResult {
    app.type_text(COMPOSER, text)?;
    app.wait_until("a way to send", PATIENCE, |screen| {
        screen.enabled(SEND) == Ok(true)
    })?;
    app.press(SEND)?;
    Ok(())
}

/// Waits for the button, which is busy until the host has answered the last send.
fn send_again(app: &mut Headless) -> TestResult {
    app.wait_until("a way to send again", PATIENCE, |screen| {
        screen
            .accessibility_state(SEND_AGAIN)
            .is_ok_and(|state| !state.busy)
    })?;
    app.press(SEND_AGAIN)?;
    Ok(())
}

#[test]
fn a_conversation_shows_what_happened() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("work 2")?;

    let mut app = open(&world, "work 2")?;

    for text in ["Now step 1.", "Now step 2.", "The last words."] {
        app.expect(&format!("text:{text}"))?;
    }
    assert_eq!(app.screen().count("role:button[shell, step 2, Done]")?, 1);
    app.press("role:button[shell, step 1, Done]")?;
    app.expect("text:Input")?;
    app.expect("text:done with step 1")?;
    assert_eq!(app.screen().count("text:/^done with/")?, 1);
    Ok(())
}

#[test]
fn scrolling_up_reads_the_beginning() -> TestResult {
    let world = World::new(&[])?;
    // Three events for each step, of which the app reads 1,000 at once.
    world.work_before("work 700")?;
    let mut app = open(&world, "work 700")?;
    let first = "role:button[shell, step 1, Done]";
    app.expect("text:The last words.")?;
    assert_eq!(app.screen().count(first)?, 0);

    for _ in 0..200 {
        if app.screen().count(first)? > 0 {
            return Ok(());
        }
        app.wheel(LIST, Point::new(Points(0.0), Points(-5_000.0)))?;
    }

    Err("the beginning does not come".into())
}

/// Scrolls up, and forgets every scroll until now.
fn leave_the_end(app: &mut Headless) -> TestResult {
    app.wheel(LIST, Point::new(Points(0.0), Points(-5_000.0)))?;
    app.expect(TO_END)?;
    app.clear_commands();
    Ok(())
}

fn has_glided(app: &Headless) -> bool {
    app.screen().commands().iter().any(|(_, command)| {
        matches!(
            command,
            Command::ScrollTo { animated: true, .. } | Command::ScrollToEnd { animated: true }
        )
    })
}

#[test]
fn the_way_to_the_end_is_a_jump() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("work 40")?;
    let mut app = open(&world, "work 40")?;
    app.expect("text:The last words.")?;

    leave_the_end(&mut app)?;
    app.press(TO_END)?;
    app.wait_for_gone(TO_END, PATIENCE)?;
    let after_press = has_glided(&app);
    leave_the_end(&mut app)?;
    send(&mut app, "say more")?;
    app.wait_for_gone(TO_END, PATIENCE)?;

    assert_eq!([after_press, has_glided(&app)], [false; 2]);
    Ok(())
}

#[test]
fn a_held_page_key_turns_more_than_one_page() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("work 40")?;
    let mut app = open(&world, "work 40")?;
    app.expect("text:The last words.")?;

    // A press would not give the field the focus here.
    app.type_text(COMPOSER, "say more")?;
    app.hold_key("pageup", 5)?;

    // One page is less than one screen, so it does not bring the button.
    app.expect(TO_END)?;
    Ok(())
}

#[test]
fn a_message_that_the_agent_has_not_taken_says_so() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    send(&mut app, "wait")?;
    app.expect("text:ok")?;
    assert_eq!(app.screen().count("text:Waiting for Codex")?, 0);
    send(&mut app, "overlook")?;
    app.expect("text:Waiting for Codex")?;
    app.press(STOP)?;

    app.expect("text:Codex gets this with your next message.")?;
    Ok(())
}

#[test]
fn every_message_that_a_hook_has_blocked_says_so() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    send(&mut app, "wait")?;
    app.expect("text:ok")?;
    send(&mut app, "overlook")?;
    app.expect("text:Waiting for Codex")?;
    app.press(STOP)?;
    app.wait_for_gone(STOP, PATIENCE)?;
    // The next agent gets this together with the message before it.
    send(&mut app, "a secret")?;

    app.expect("text:A hook in your Codex settings has blocked several messages.")?;
    assert_eq!(app.screen().count("text:Codex did not get this.")?, 2);
    Ok(())
}

#[test]
fn an_agent_can_be_stopped_and_goes_on() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    send(&mut app, "wait")?;
    app.expect("text:ok")?;
    app.expect("text:Working…")?;
    app.press(STOP)?;
    app.expect("text:Stopped")?;
    app.wait_for_gone(STOP, PATIENCE)?;
    send(&mut app, "say more")?;
    app.expect("text:more")?;

    let texts = ["say hello", "wait", "say more"].map(|text| format!("[\"{text}\"]\n"));
    assert_eq!(world.known()?, texts.concat());
    Ok(())
}

#[test]
fn a_session_whose_folder_leads_elsewhere_asks_again() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;
    let (project, other) = (world.project(), world.project().with_file_name("other"));
    fs::rename(&project, &other)?;
    symlink(&other, &project)?;

    send(&mut app, "say more")?;
    app.expect("role:dialog[Do you trust the files in \"other\"?]")?;
    assert_eq!(world.known()?, "[\"say hello\"]\n");
    app.press("role:button[Trust and Start]")?;

    app.expect("text:more")?;
    Ok(())
}

#[test]
fn every_end_is_in_the_conversation() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    send(&mut app, "fail Out of credit")?;
    app.expect("text:Out of credit")?;
    send(&mut app, "crash")?;
    app.expect("text:Codex ended unexpectedly.")?;
    app.expect("text:/^exit status: 3\\nout of memory$/")?;
    send(&mut app, "wait")?;
    app.expect("text:Working…")?;
    app.expect("text:ok")?;

    let later = world.after_power_failure()?;
    let mut app = later.start()?;
    app.expect("role:treeitem[/^say hello, Failed · web-shop, /]")?;
    app.press("role:treeitem[/^say hello, /]")?;
    app.expect("text:EvoMix was closed while Codex was working.")?;
    Ok(())
}

#[test]
fn send_again_shows_only_when_nothing_has_happened() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    send(&mut app, "fail Out of credit")?;
    send_again(&mut app)?;
    app.wait_until("a second failure", PATIENCE, |screen| {
        screen.count("text:Out of credit") == Ok(2)
    })?;
    // It says something before that.
    send(&mut app, "crash")?;
    app.expect("text:Codex ended unexpectedly.")?;

    assert_eq!(app.screen().count(SEND_AGAIN)?, 0);
    Ok(())
}

#[test]
fn long_output_is_cut_in_the_middle() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("print 200000")?;
    let mut app = open(&world, "print 200000")?;

    let call = "role:button[shell, print 200000, Done]";
    app.expect(call)?;
    app.press(call)?;
    app.expect("text:184 KB are not shown.")?;
    app.press("role:button[Copy All]")?;
    app.wait_until("a copy", PATIENCE, |screen| screen.clipboard().is_some())?;

    assert_eq!(app.screen().clipboard().map(str::len), Some(200_000));
    Ok(())
}

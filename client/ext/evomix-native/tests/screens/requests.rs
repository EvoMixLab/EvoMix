//! What an agent asks, and what a person can do about it.

use nsh_testing::Headless;

use crate::TestResult;
use crate::conversation::{COMPOSER, open};
use crate::world::{PATIENCE, Patient, World};

const PANEL: &str = "id:request-panel";
const ALLOW: &str = "role:button[Allow Once]";
const ALLOW_KEYS: &str = "cmd+alt+enter";

/// The app with a session whose agent waits for an answer to this.
fn asked(world: &World, text: &str) -> TestResult<Headless> {
    world.work_before("say hello")?;
    let mut app = open(world, "say hello")?;
    app.type_text(COMPOSER, text)?;
    app.press_key("enter")?;
    app.expect(PANEL)?;
    Ok(app)
}

/// Waits until a press counts.
fn until_on(app: &mut Headless, button: &str) -> TestResult {
    app.wait_until("a button that answers", PATIENCE, |screen| {
        screen
            .accessibility_state(button)
            .is_ok_and(|state| !state.busy)
    })?;
    Ok(())
}

fn press(app: &mut Headless, button: &str) -> TestResult {
    until_on(app, button)?;
    app.press(button)?;
    Ok(())
}

fn until_answered(app: &mut Headless) -> TestResult {
    app.wait_until("no more requests", PATIENCE, |screen| {
        screen.count(PANEL) == Ok(0)
    })?;
    Ok(())
}

#[test]
fn nothing_runs_before_a_yes() -> TestResult {
    let world = World::new(&[])?;
    let done = world.project().join("done.txt");
    let mut app = asked(&world, "ask to run: touch done.txt")?;
    app.expect("text:Codex wants to run a command")?;
    app.expect("text:touch done.txt")?;
    until_on(&mut app, ALLOW)?;
    assert!(!done.exists());

    app.press(ALLOW)?;
    app.expect("text:I go on.")?;

    assert!(done.exists());
    assert_eq!(app.screen().count(PANEL)?, 0);
    Ok(())
}

#[test]
fn a_command_can_be_allowed_for_the_session() -> TestResult {
    let world = World::new(&[])?;
    let mut app = asked(&world, "ask to run: touch done.txt")?;

    // The check box counts from the same moment on.
    until_on(&mut app, ALLOW)?;
    app.press("role:checkbox[Allow exactly this command for this session]")?;
    app.press("role:button[Allow for This Session]")?;
    app.expect("text:I go on.")?;
    let again = "ask to run: touch done.txt\nask to run: ls";
    app.type_text(COMPOSER, again)?;
    app.press_key("enter")?;

    // The stand-in asks about the first one first, if it asks at all.
    app.expect(&format!("{PANEL} >> text:ls"))?;
    assert_eq!(world.answers()?, "run touch done.txt: acceptForSession\n");
    Ok(())
}

#[test]
fn a_key_that_is_held_down_answers_one_request() -> TestResult {
    let world = World::new(&[])?;
    let two = "ask to run: touch one.txt\nask to run: touch two.txt";
    let mut app = asked(&world, two)?;
    app.expect("text:1 of 2")?;
    until_on(&mut app, ALLOW)?;

    app.hold_key(ALLOW_KEYS, 50)?;
    app.expect("text:touch two.txt")?;
    until_on(&mut app, ALLOW)?;

    assert_eq!(world.answers()?, "run touch one.txt: accept\n");
    Ok(())
}

#[test]
fn a_refusal_ends_the_turn_with_all_that_it_asks() -> TestResult {
    let world = World::new(&[])?;
    let two = "ask to run: touch one.txt\nask to run: touch two.txt";
    let mut app = asked(&world, two)?;

    press(&mut app, "role:button[Refuse]")?;
    until_answered(&mut app)?;
    app.expect("text:Tell Codex what to do instead")?;
    app.type_text(COMPOSER, "say Then I take the other one")?;
    app.press_key("enter")?;
    app.expect("text:Then I take the other one")?;

    assert_eq!(world.answers()?, "run touch one.txt: cancel\n");
    for name in ["one.txt", "two.txt"] {
        assert!(!world.project().join(name).exists());
    }
    Ok(())
}

#[test]
fn a_refusal_with_a_reason_lets_the_agent_go_on_with_it() -> TestResult {
    let world = World::new(&[])?;
    let mut app = asked(&world, "ask to run: touch no.txt")?;

    press(&mut app, "role:button[More Ways to Refuse]")?;
    app.press("role:menuitem[Refuse with a Reason…]")?;
    app.type_text(
        "label:What should Codex do instead?",
        "say We use pnpm here",
    )?;
    app.press_key("enter")?;
    app.expect("text:We use pnpm here")?;

    assert_eq!(world.answers()?, "run touch no.txt: decline\n");
    assert!(world.known()?.ends_with("[\"say We use pnpm here\"]\n"));
    assert!(!world.project().join("no.txt").exists());
    Ok(())
}

#[test]
fn after_a_restart_nobody_is_asked_any_more() -> TestResult {
    let world = World::new(&[])?;
    let app = asked(&world, "ask to run: touch done.txt")?;
    let later = world.after_power_failure()?;
    drop(app);

    let mut app = open(&later, "say hello")?;
    let call = "role:button[/^shell, .*touch done.txt.*, Stopped$/]";
    app.expect(call)?;
    app.press(call)?;
    app.expect("text:Not answered")?;

    assert_eq!(app.screen().count(PANEL)?, 0);
    Ok(())
}

//! From the choices of a person to an agent that works.

use std::fs;

use nsh_core::PasteEvent;
use nsh_testing::Headless;

use crate::TestResult;
use crate::stand_in::programs;
use crate::world::{PATIENCE, Patient, World};

const COMPOSER: &str = "label:What should the agent do?";
const SEND: &str = "role:button[Send]";
const NEW: &str = "role:button[New Session]";
const TRUST: &str = "role:button[Trust and Start]";
const AGENTS: &str = "role:button[Choose an Agent]";
const DEFAULT_MODEL: &str = "role:button[Default Model]";

pub fn choose_folder(app: &mut Headless, world: &World) -> TestResult {
    app.on_open_dialog(vec![world.project()])?;
    app.expect("role:button[Choose a Folder]")?;
    app.press("role:button[Choose a Folder]")?;
    app.press("role:menuitem[Choose Another Folder…]")?;
    app.expect("text:/^Codex works in .*web-shop with your own sign-in\\.$/")?;
    Ok(())
}

fn written(app: &Headless) -> Result<Option<&str>, String> {
    app.screen().input_text(COMPOSER)
}

#[test]
fn nothing_starts_before_the_question_is_answered() -> TestResult {
    let world = World::new(&[])?;
    let mut app = world.start()?;
    choose_folder(&mut app, &world)?;
    app.type_text(COMPOSER, "say hello")?;

    app.press_key("enter")?;
    app.expect("role:dialog[Do you trust the files in \"web-shop\"?]")?;
    let real = fs::canonicalize(world.project())?.display().to_string();
    assert!(app.screen().texts().contains(&real.as_str()), "{real}");
    // A second Return says no.
    app.press_key("enter")?;
    app.wait_for_gone(TRUST, PATIENCE)?;
    assert_eq!(written(&app)?, Some("say hello"));
    app.expect("text:/^No sessions yet/")?;

    app.press(SEND)?;
    app.expect(TRUST)?;
    app.press(TRUST)?;
    app.expect("role:treeitem[/^say hello, Finished · web-shop, /]")?;

    // The next one in this folder starts at once.
    app.press(NEW)?;
    assert_eq!(written(&app)?, Some(""));
    app.type_text(COMPOSER, "say more")?;
    app.press(SEND)?;
    app.expect("role:treeitem[/^say more, Finished/]")?;
    Ok(())
}

#[test]
fn an_agent_that_cannot_be_used_says_why_until_that_is_repaired() -> TestResult {
    let install = "text:/^EvoMix works with Codex 0\\.160\\.0 or later and Claude Code 2\\.1\\.335 or later\\. Install one of them, and then check again\\.$/";
    let world = World::new(&[("STAND_IN_VERSION", "0.150.0")])?;
    let mut app = world.start()?;
    app.expect("text:No agent is ready.")?;
    app.expect(install)?;
    app.press(AGENTS)?;
    app.expect("role:menuitemradio[Codex (0.150.0 is too old, 0.160.0 is needed)]")?;
    app.expect("role:menuitemradio[Claude Code (not installed)]")?;

    let nothing = tempfile::tempdir()?;
    world.set_shell(nothing.path(), &[])?;
    app.press("role:menuitem[Check Again]")?;
    app.press(AGENTS)?;
    app.expect("role:menuitemradio[Codex (not installed)]")?;
    app.expect("role:menuitemradio[Claude Code (not installed)]")?;

    world.set_shell(&programs(), &[("STAND_IN_VERSION", "unknown")])?;
    app.press("role:menuitem[Check Again]")?;
    app.expect("text:No agent is ready.")?;
    app.expect(install)?;
    app.press(AGENTS)?;
    app.expect("role:menuitemradio[Codex (does not start)]")?;
    app.expect("role:menuitemradio[Claude Code (not installed)]")?;
    app.press("role:menuitem[Check Again]")?;
    app.expect("text:No agent is ready.")?;

    world.break_shell(3)?;
    app.press("role:button[Check Again]")?;
    app.expect("text:/^EvoMix cannot read the settings of your shell/")?;
    app.expect("text:/exit status: 3/")?;

    world.set_shell(&programs(), &[])?;
    app.press("role:button[Check Again]")?;
    app.expect("role:button[Codex]")?;
    Ok(())
}

#[test]
fn the_chosen_model_reaches_the_agent() -> TestResult {
    let world = World::new(&[("STAND_IN_MODELS", "refuse")])?;
    let mut app = world.start()?;
    choose_folder(&mut app, &world)?;
    app.press(DEFAULT_MODEL)?;
    app.expect("role:menuitem[The models could not be loaded]")?;
    app.press("role:menuitemradio[Default Model]")?;

    world.set_shell(&programs(), &[])?;
    app.press("role:button[Codex]")?;
    app.press("role:menuitem[Check Again]")?;
    app.expect("text:/^Codex works in /")?;
    app.press(DEFAULT_MODEL)?;
    app.expect("role:menuitemradio[Small]")?;
    app.press("role:menuitemradio[Small]")?;
    app.type_text(COMPOSER, "say hello")?;
    app.press(SEND)?;
    app.expect(TRUST)?;
    app.press(TRUST)?;

    app.expect("text:/^Codex · gpt-small · /")?;
    app.expect("role:treeitem[/^say hello, Finished/]")?;
    let opened = world.opened()?;
    assert!(opened.contains(r#""model":"gpt-small""#), "{opened}");
    // The next session has the same choices.
    app.press(NEW)?;
    app.expect("role:button[Small]")?;
    Ok(())
}

#[test]
fn the_next_start_has_the_same_text_and_choices() -> TestResult {
    let world = World::new(&[])?;
    let mut first = world.start()?;
    choose_folder(&mut first, &world)?;
    first.press(DEFAULT_MODEL)?;
    first.expect("role:menuitemradio[Large]")?;
    first.press("role:menuitemradio[Large]")?;
    first.type_text(COMPOSER, "say hello")?;
    first.press("role:button[Server]")?;
    drop(first);

    let mut second = world.start()?;

    second.expect("text:/^Codex works in /")?;
    assert_eq!(written(&second)?, Some("say hello"));
    for choice in ["web-shop", "Codex", "Large"] {
        let button = format!("role:button[{choice}]");
        assert_eq!(second.screen().count(&button)?, 1, "{choice}");
    }
    Ok(())
}

#[test]
fn what_the_host_refuses_comes_back() -> TestResult {
    let world = World::new(&[])?;
    let mut app = world.start()?;
    choose_folder(&mut app, &world)?;
    // A paste of more than a million characters becomes a file, so the text comes in two parts.
    let part = "x\n".repeat(300_000);
    let long = part.repeat(2);
    for _ in 0..2 {
        let mut content = PasteEvent::default();
        content.text.clone_from(&part);
        app.paste(COMPOSER, &content)?;
    }
    app.press(SEND)?;
    app.expect("text:This message is too long for Codex.")?;
    assert!(written(&app)? == Some(long.as_str()));

    app.clear(COMPOSER)?;
    app.type_text(COMPOSER, "say hello")?;
    fs::remove_dir(world.project())?;
    app.press(SEND)?;
    app.expect("text:EvoMix cannot open \"web-shop\".")?;
    app.expect("text:/^No such file or directory/")?;
    assert_eq!(written(&app)?, Some("say hello"));
    Ok(())
}

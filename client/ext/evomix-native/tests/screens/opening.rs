//! What a person sees when they open EvoMix.

use std::fs;
use std::process::Command;

use crate::TestResult;
use crate::world::{Patient, World};

const EMPTY: &str = "text:/^No sessions yet/";
const TRY_AGAIN: &str = "role:button[Try Again]";
const QUIT: &str = "role:button[Quit]";
const SHOW: &str = "role:button[Show in Finder]";

#[test]
fn a_session_of_the_last_start_is_in_the_list() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;

    let mut app = world.start()?;

    app.expect("role:treeitem[/^say hello, Finished · web-shop, /]")?;
    Ok(())
}

#[test]
fn a_second_copy_says_that_the_sessions_are_in_use() -> TestResult {
    let world = World::new(&[])?;
    let mut first = world.start()?;
    first.expect(EMPTY)?;

    let mut second = world.start()?;
    second.expect("text:EvoMix is already open.")?;
    assert_eq!(second.screen().count(QUIT)?, 1);
    drop(first);
    second.press(TRY_AGAIN)?;

    second.expect(EMPTY)?;
    Ok(())
}

#[test]
fn sessions_of_a_newer_version_need_an_update() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let later = "INSERT INTO _sqlx_migrations \
                 (version, description, success, checksum, execution_time) \
                 VALUES (999, 'later', TRUE, x'00', 0);";
    let mut sqlite = Command::new("sqlite3");
    assert!(sqlite.arg(world.database()).arg(later).status()?.success());

    let mut app = world.start()?;

    app.expect("text:Your sessions need a newer EvoMix.")?;
    assert_eq!(app.screen().count(TRY_AGAIN)?, 0);
    assert_eq!(app.screen().count(SHOW)?, 0);
    app.press(QUIT)?;
    assert!(app.quit());
    Ok(())
}

#[test]
fn sessions_that_cannot_be_opened_say_why_until_that_is_repaired() -> TestResult {
    for (title, reason) in [
        (
            "The file with your sessions is damaged.",
            "file is not a database",
        ),
        ("EvoMix cannot open your sessions.", "Is a directory"),
    ] {
        let world = World::new(&[])?;
        let database = world.database();
        let is_damaged = title.contains("damaged");
        if is_damaged {
            fs::write(&database, "somebody's notes\n".repeat(500))?;
        } else {
            fs::create_dir(&database)?;
        }
        let mut app = world.start()?;
        app.expect(&format!("text:{title}"))?;
        let cause = app.screen().texts().join("\n");
        assert!(cause.contains(&database.display().to_string()), "{cause}");
        assert!(cause.contains(reason), "{cause}");
        assert_eq!(app.screen().count(SHOW)?, 1);

        // Nothing has changed yet.
        app.press(TRY_AGAIN)?;
        app.expect(&format!("text:{title}"))?;
        if is_damaged {
            fs::remove_file(&database)?;
        } else {
            fs::remove_dir(&database)?;
        }
        app.press(TRY_AGAIN)?;

        app.expect(EMPTY)?;
    }
    Ok(())
}

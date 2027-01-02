//! A title that a person gives a session.

use crate::TestResult;
use crate::conversation::open;
use crate::world::{PATIENCE, Patient, World};

const TITLE: &str = "label:Title";

#[test]
fn a_new_title_shows_in_the_list_also_after_the_next_start() -> TestResult {
    let world = World::new(&[])?;
    world.work_before("say hello")?;
    let mut app = open(&world, "say hello")?;

    app.press("role:button[More]")?;
    app.press("role:menuitem[Rename…]")?;
    app.expect(TITLE)?;
    app.clear(TITLE)?;
    app.type_text(TITLE, "The first greeting")?;
    app.press("role:button[Rename]")?;
    app.wait_for_gone(TITLE, PATIENCE)?;
    app.expect("role:treeitem[/^The first greeting, /]")?;
    drop(app);

    open(&world, "The first greeting")?;
    Ok(())
}

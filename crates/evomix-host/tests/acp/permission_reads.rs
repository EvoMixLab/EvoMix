//! Which file or folder a request names when Claude Code wants to read through a link.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::{env, fs};

use serde_json::{Value, json};

use crate::TestResult;
use crate::permission_hook::PostedHook;
use crate::receiver_setup::{LONG_EXPIRY, ReceiverSetup, permission_body};

/// A project in `work`, with links to `outside` and one that leads nowhere.
fn prepare(root: &Path) -> TestResult<PathBuf> {
    let work = root.join("work");
    fs::create_dir(&work)?;
    fs::create_dir(root.join("outside"))?;
    fs::write(root.join("outside/key"), "secret")?;
    symlink("../outside/key", work.join("notes.txt"))?;
    symlink("../outside", work.join("folder"))?;
    symlink("../nowhere", work.join("lost"))?;
    Ok(work)
}

/// What the request says about the place. `who` has the fields of a subagent, or nothing.
async fn place_of(
    setup: &ReceiverSetup,
    work: &Path,
    who: &Value,
    (tool, input): (&str, Value),
) -> TestResult<Option<Value>> {
    let mut body = permission_body(tool, input, json!([]));
    body["cwd"] = json!(work);
    for (name, value) in who.as_object().into_iter().flatten() {
        body[name] = value.clone();
    }
    let hook = PostedHook::post(setup.receiver.hook_url("PermissionRequest"), body);
    let received = setup.mock.next_permission().await?;
    setup.select_option(&received, "reject-once");
    hook.reply().await?;
    let meta = received.request.meta.ok_or("no `_meta`")?;
    Ok(meta.get("evomix/reads").cloned())
}

#[tokio::test]
async fn a_link_is_followed_to_what_claude_code_would_read() -> TestResult {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    let work = prepare(&root)?;
    let home = env::home_dir().ok_or("a home folder")?.canonicalize()?;
    let setup = ReceiverSetup::start("acp-live", LONG_EXPIRY).await?;
    let read = |name: &str| ("Read", json!({"file_path": work.join(name)}));
    let cases = [
        (read("notes.txt"), Some(root.join("outside/key"))),
        (read("folder/new.txt"), Some(root.join("outside/new.txt"))),
        (read("new/plain.txt"), Some(work.join("new/plain.txt"))),
        (read("lost"), None),
        (("Read", json!({})), None),
        (
            ("Grep", json!({"path": "folder"})),
            Some(root.join("outside")),
        ),
        // Claude Code takes `..` from the name, and not from where the link leads.
        (
            ("Grep", json!({"path": "folder/../../outside"})),
            Some(root.join("outside")),
        ),
        (("Grep", json!({"path": "~"})), Some(home)),
        (("Glob", json!({"pattern": "*.txt"})), Some(work.clone())),
        (("Bash", json!({"command": "cat notes.txt"})), None),
    ];
    for (call, place) in cases {
        let name = format!("{call:?}");
        let expected = place.map(|place| json!(place));
        assert_eq!(
            place_of(&setup, &work, &json!({}), call).await?,
            expected,
            "{name}"
        );
    }

    let subagent = json!({"agent_id": "a1", "agent_type": "Explore"});
    let place = place_of(&setup, &work, &subagent, read("notes.txt")).await?;
    assert_eq!(place, Some(json!(root.join("outside/key"))));
    setup.receiver.close();
    Ok(())
}

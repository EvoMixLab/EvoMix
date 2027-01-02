//! Which file or folder a request names when Claude Code wants to read through a link.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use evomix_host::acp::HookReceiverConfig;
use serde_json::{Value, json};

use crate::TestResult;
use crate::mock::MockPermissionChannel;
use crate::permission_hook::PostedHook;
use crate::receiver_setup::{
    AMPLE_QUEUE, LONG_EXPIRY, ReceiverSetup, permission_body, receiver_config,
};

/// A project in `work`, with links to `outside`, to a file that is not there, and to itself.
fn prepare(root: &Path) -> TestResult<PathBuf> {
    let work = root.join("work");
    fs::create_dir(&work)?;
    fs::create_dir(root.join("outside"))?;
    fs::write(root.join("outside/key"), "secret")?;
    symlink("../outside/key", work.join("notes.txt"))?;
    symlink("../outside", work.join("folder"))?;
    symlink("./../nowhere", work.join("lost"))?;
    symlink("round", work.join("round"))?;
    Ok(work)
}

/// A receiver for a Claude Code whose `HOME` is in `root`.
async fn start(root: &Path) -> TestResult<ReceiverSetup> {
    let config = HookReceiverConfig {
        home: Some(root.join("home")),
        ..receiver_config("acp-live", LONG_EXPIRY)
    };
    ReceiverSetup::start_with(MockPermissionChannel::new(false), config, AMPLE_QUEUE).await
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
    let setup = start(&root).await?;
    let read = |name: &str| ("Read", json!({"file_path": work.join(name)}));
    let cases = [
        (read("notes.txt"), root.join("outside/key")),
        (read("folder/new.txt"), root.join("outside/new.txt")),
        (read("new/plain.txt"), work.join("new/plain.txt")),
        (read("lost"), root.join("nowhere")),
        (("Grep", json!({"path": "folder"})), root.join("outside")),
        // Claude Code takes `..` from the name, and not from where the link leads.
        (
            ("Grep", json!({"path": "folder/../../outside"})),
            root.join("outside"),
        ),
        (("Grep", json!({"path": "~"})), root.join("home")),
        (
            ("Grep", json!({"path": "~/../outside/key"})),
            root.join("outside/key"),
        ),
        (("Grep", json!({"path": "~a"})), work.join("~a")),
        (
            ("Grep", json!({"path": "cafe\u{301}"})),
            work.join("caf\u{e9}"),
        ),
        (("Glob", json!({"pattern": "*.txt"})), work.clone()),
        (("Glob", json!({"pattern": " /etc/*.txt"})), work.clone()),
        // An absolute pattern says itself where to search, whatever the path is.
        (
            (
                "Glob",
                json!({"pattern": work.join("folder/**/*.txt"), "path": "new"}),
            ),
            root.join("outside"),
        ),
        // Without a sign, it looks for the last name in the folder above.
        (
            ("Glob", json!({"pattern": work.join("notes.txt")})),
            work.clone(),
        ),
        (
            ("Glob", json!({"pattern": work.join("folder/")})),
            work.clone(),
        ),
        (("Glob", json!({"pattern": "/*.txt"})), "/".into()),
        (("Glob", json!({"pattern": "/"})), "/".into()),
        (
            ("Glob", json!({"pattern": work.join("folder/../*.txt")})),
            work.clone(),
        ),
        (
            ("Glob", json!({"pattern": work.join("new/fold\\er/*.txt")})),
            work.join("new/fold\\er"),
        ),
        (
            ("Glob", json!({"pattern": work.join("new/fold\\*er/a.txt")})),
            work.join("new"),
        ),
    ];
    for (call, place) in cases {
        let name = format!("{call:?}");
        let found = place_of(&setup, &work, &json!({}), call).await?;
        assert_eq!(found, Some(json!(place)), "{name}");
    }

    let subagent = json!({"agent_id": "a1", "agent_type": "Explore"});
    let place = place_of(&setup, &work, &subagent, read("notes.txt")).await?;
    assert_eq!(place, Some(json!(root.join("outside/key"))));
    setup.receiver.close();
    Ok(())
}

#[tokio::test]
async fn a_place_that_nobody_can_tell_is_not_named() -> TestResult {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    let work = prepare(&root)?;
    let setup = start(&root).await?;
    let calls = [
        ("Read", json!({"file_path": work.join("round")})),
        ("Read", json!({})),
        ("Bash", json!({"command": "cat notes.txt"})),
        // Without the blank this is another place.
        ("Grep", json!({"path": " /etc"})),
        ("Glob", json!({"path": "\u{feff}/etc"})),
        ("Glob", json!({"pattern": "/etc /*.txt"})),
    ];
    // The first ones are on another computer or are other names of macOS for any file. And the last one is
    // something else for each program.
    let unclear = [
        "/net/example.invalid/notes",
        "/System/Volumes/Data/net/example.invalid/notes",
        "/.vol/16777234/2",
        "/.nofollow/etc/hosts",
        "/.resolve/0/etc/hosts",
        "/dev/fd/3",
    ];
    let unclear = unclear.map(|path| ("Read", json!({ "file_path": path })));
    for call in calls.into_iter().chain(unclear) {
        let name = format!("{call:?}");
        let found = place_of(&setup, &work, &json!({}), call).await?;
        assert_eq!(found, None, "{name}");
    }
    setup.receiver.close();
    Ok(())
}

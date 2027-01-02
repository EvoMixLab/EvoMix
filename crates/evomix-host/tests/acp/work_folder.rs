//! Where Claude Code works: in the folder of the session, or in a worktree. `cwd` does not say it, because it also
//! follows every `cd`.

use serde_json::{Value, json};

use crate::TestResult;
use crate::http_client::post_url;
use crate::mock_driver::MockDriver;
use crate::wire_session::WireSession;

/// What a hook says: its event, the tool, and `cwd`. The event `a/PreToolUse` is one of the subagent `a`.
type Said = [&'static str; 3];

const BEGIN: Said = ["UserPromptSubmit", "", "/work"];
const ENTER: Said = ["PostToolUse", "EnterWorktree", "/worktree"];
const GO_DOWN: Said = ["PostToolUse", "Bash", "/worktree/client"];

/// What a request for a permission says after these hooks.
async fn told_after(hooks: &[Said]) -> TestResult<Value> {
    let session = WireSession::start(MockDriver::new()).await?;
    for [event, tool, folder] in hooks {
        let mut body = json!({"session_id": "s", "cwd": folder, "tool_name": tool, "tool_input": {},
            "tool_use_id": "t1", "tool_response": {}, "prompt": "go on"});
        let (agent, event) = event.split_once('/').unwrap_or(("", event));
        if !agent.is_empty() {
            body["agent_id"] = json!(agent);
        }
        let url = session.record.hook_url(event)?;
        assert_eq!(post_url(&url, &body).await?.status, 200, "{event}");
    }
    let hook = session.post_permission("Bash", json!({"command": "ls"}), json!([]))?;
    let permission = session.client.next_permission_request().await?;
    let told = permission["params"]["_meta"]["evomix/workFolder"].clone();
    hook.hang_up();
    session.client.shutdown_and_join().await??;
    Ok(told)
}

#[tokio::test]
async fn only_a_worktree_moves_the_work() -> TestResult {
    let cases: [(&[Said], &str); 5] = [
        (&[BEGIN, ["PostToolUse", "Bash", "/work/client"]], "/work"),
        (&[BEGIN, ENTER, GO_DOWN], "/worktree"),
        (
            &[
                BEGIN,
                ENTER,
                GO_DOWN,
                ["PostToolUse", "ExitWorktree", "/work"],
            ],
            "/work",
        ),
        // A session that goes on later is still in its worktree, but its first hook names the first folder.
        (
            &[
                ["SessionStart", "", "/work"],
                ["UserPromptSubmit", "", "/worktree"],
                GO_DOWN,
            ],
            "/worktree",
        ),
        (
            &[["a/PreToolUse", "Bash", "/work/.claude/worktrees/a"], BEGIN],
            "/work",
        ),
    ];
    for (hooks, expected) in cases {
        assert_eq!(told_after(hooks).await?, json!(expected), "{hooks:?}");
    }
    Ok(())
}

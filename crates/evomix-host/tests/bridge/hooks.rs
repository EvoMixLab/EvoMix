//! Requests over the real ACP server of this crate: from the hook that Claude Code posts to the reply
//! that it gets.

use std::sync::Arc;

use evomix_host::Event;
use evomix_protocol::{
    About, Action, Answer, Detail, EditKind, FileEdit, Grant, NotCompared, Request,
};
use serde_json::{Value, json};

use crate::TestResult;
use crate::link::{Link, has_asked, has_ready, has_waiting};
use crate::stand_in::StandIn;

const DECLINED: &str = "The user declined this tool use.";

/// What Claude Code suggests for a change to a file.
fn all_changes() -> Value {
    json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}])
}

/// What the person sees of it.
fn every_change() -> Vec<Grant> {
    let commands = ["mkdir", "touch", "rm", "rmdir", "mv", "cp", "sed"];
    vec![Grant::FileChanges {
        folders: vec!["/work".to_owned()],
        commands: commands.map(str::to_owned).to_vec(),
    }]
}

/// Claude Code suggests to write its rules into the settings of the project.
fn rules(rules: Value, destination: &str) -> Value {
    json!([{"type": "addRules", "rules": rules, "behavior": "allow", "destination": destination}])
}

fn file(path: &str, kind: EditKind, difference: &str, not_compared: Option<NotCompared>) -> Action {
    Action::Files(vec![FileEdit {
        path: path.to_owned(),
        leads_to: None,
        is_outside: false,
        kind,
        difference: difference.to_owned(),
        not_compared,
    }])
}

fn tool(server: Option<&str>, name: &str, field: &str, value: &str) -> Action {
    Action::Tool {
        server: server.map(str::to_owned),
        name: name.to_owned(),
        about: None,
        input: vec![Detail {
            name: field.to_owned(),
            value: value.to_owned(),
        }],
    }
}

/// A session over the real server, with the driver that posts the hooks.
struct Session {
    driver: Arc<StandIn>,
    link: Link,
}

impl Session {
    async fn open() -> TestResult<Self> {
        let driver = Arc::new(StandIn::default());
        let mut link = Link::open(driver.clone(), None).await?;
        link.read_until(has_ready).await?;
        link.take_events();
        Ok(Self { driver, link })
    }

    /// Claude Code posts this hook in a new turn. Returns the request and what came before it.
    async fn ask(&mut self, hook: &Value) -> TestResult<(String, Request, Vec<Event>)> {
        self.link.send(&hook.to_string()).await?;
        self.link.read_until(has_asked).await?;
        let mut events = self.link.take_events();
        match events.pop() {
            Some(Event::Asked { id, request }) => Ok((id, *request, events)),
            other => Err(format!("a request at the end, not {other:?}").into()),
        }
    }

    /// The decision that the hook gets for this answer. Then the turn ends.
    async fn reply(&mut self, id: &str, answer: &Answer) -> TestResult<Value> {
        self.link.answer(id, answer).await?;
        self.link.read_until(has_waiting).await?;
        let events = self.link.take_events();
        let is_wrong = |event: &Event| matches!(event, Event::Failed(_) | Event::Withdrawn { .. });
        assert!(!events.iter().any(is_wrong), "{events:?}");
        assert!(!self.link.start_again, "the session goes on");
        let replies = self.driver.replies.lock();
        let replies = replies.map_err(|_| "the replies are poisoned")?;
        let reply = replies.last().ok_or("no reply")?;
        assert_eq!(
            reply["hookSpecificOutput"]["hookEventName"],
            "PermissionRequest"
        );
        Ok(reply["hookSpecificOutput"]["decision"].clone())
    }
}

/// The tool, its input, what Claude Code suggests, and what the person sees of them.
type Row = (&'static str, Value, Value, Action, Vec<Grant>);

fn commands_and_files() -> Vec<Row> {
    let command = Action::Command {
        command: "npm test".to_owned(),
        folder: "/work/client".to_owned(),
        shell: None,
        rights: Vec::new(),
    };
    vec![
        (
            "Bash",
            json!({"command": "npm test"}),
            rules(
                json!([{"toolName": "Bash", "ruleContent": "npm test"}]),
                "localSettings",
            ),
            command,
            vec![Grant::SameCommand { folder: None }],
        ),
        (
            "Write",
            json!({"file_path": "/work/a.txt", "content": "one\n"}),
            all_changes(),
            file(
                "/work/a.txt",
                EditKind::Create,
                "@@ -0,0 +1 @@\n+one\n",
                None,
            ),
            every_change(),
        ),
        (
            "Edit",
            json!({"file_path": "/work/a.txt", "old_string": "one", "new_string": "two"}),
            all_changes(),
            file(
                "/work/a.txt",
                EditKind::Change,
                "-one\n+two\n",
                Some(NotCompared::NotFound),
            ),
            every_change(),
        ),
    ]
}

fn reading_and_others() -> Vec<Row> {
    let notes = json!([{"toolName": "Read", "ruleContent": "//work/notes/**"}]);
    let folder = vec![Grant::Folders(vec!["/work/notes".to_owned()])];
    let plan = Action::Plan {
        text: "1. Build".to_owned(),
        file: None,
    };
    let fetch = Action::Fetch {
        address: "https://example.com/a".to_owned(),
    };
    vec![
        (
            "Read",
            json!({"file_path": "/work/notes/a.md"}),
            rules(notes.clone(), "session"),
            Action::Read("/work/notes/a.md".to_owned()),
            folder.clone(),
        ),
        (
            "Grep",
            json!({"path": "/work/notes"}),
            rules(notes, "session"),
            Action::Read("/work/notes".to_owned()),
            folder,
        ),
        (
            "WebFetch",
            json!({"url": "https://example.com/a"}),
            rules(
                json!([{"toolName": "WebFetch", "ruleContent": "domain:example.com"}]),
                "localSettings",
            ),
            fetch,
            vec![Grant::SameAddress],
        ),
        (
            "ExitPlanMode",
            json!({"plan": "1. Build"}),
            json!([]),
            plan,
            every_change(),
        ),
        (
            "mcp__github__create_issue",
            json!({"title": "Bug"}),
            rules(
                json!([{"toolName": "mcp__github__create_issue"}]),
                "localSettings",
            ),
            tool(Some("github"), "create_issue", "title", "Bug"),
            vec![Grant::SameTool],
        ),
        (
            "NotebookEdit",
            json!({"notebook_path": "/work/a.ipynb", "new_source": "x"}),
            all_changes(),
            file(
                "/work/a.ipynb",
                EditKind::Change,
                "+x\n",
                Some(NotCompared::Unclear),
            ),
            every_change(),
        ),
    ]
}

/// Every answer that the request takes, and the decision that it has to become. `yes` is the one for once.
fn answers(yes: Value, lasting: &Value) -> Vec<(Answer, Value)> {
    let refuse = |reason: Option<&str>, goes_on| Answer::Refuse {
        reason: reason.map(str::to_owned),
        goes_on,
    };
    let denied = |message: &str, interrupt| json!({"behavior": "deny", "message": message, "interrupt": interrupt});
    let mut for_longer = yes.clone();
    for_longer["updatedPermissions"] = lasting.clone();
    for_longer["updatedPermissions"][0]["destination"] = json!("session");
    vec![
        (refuse(None, false), denied(DECLINED, true)),
        (refuse(None, true), denied(DECLINED, false)),
        (refuse(Some("Not now"), true), denied("Not now", false)),
        (Answer::Allow { grants: vec![0] }, for_longer),
        (Answer::Allow { grants: Vec::new() }, yes),
    ]
}

#[tokio::test]
async fn every_tool_is_asked_for_and_every_answer_has_its_reply() -> TestResult {
    let mut session = Session::open().await?;
    for (tool, input, suggestion, action, grants) in
        commands_and_files().into_iter().chain(reading_and_others())
    {
        let server = json!({"name": "github", "source": "user"});
        let server = tool.starts_with("mcp__").then_some(server);
        let hook = json!({"cwd": "/work/client", "tool_name": tool, "tool_input": input,
            "permission_mode": "default", "permission_suggestions": suggestion,
            "mcp_server": server});
        let (yes, lasting) = match tool {
            // Claude Code suggests nothing with a plan, so the server offers this by itself.
            "ExitPlanMode" => (
                json!({"behavior": "allow", "updatedInput": input}),
                all_changes(),
            ),
            _ => (json!({"behavior": "allow"}), suggestion),
        };
        for (answer, expected) in answers(yes, &lasting) {
            let (id, request, before) = session.ask(&hook).await?;
            let Some(Event::ToolStarted { id: call, .. }) = before.last() else {
                return Err(format!("{tool}: a call in front, not {before:?}").into());
            };
            assert_eq!(request.call.as_ref(), Some(call), "{tool}");
            let About::Approval(approval) = request.about else {
                return Err(format!("{tool}: something to allow, not {request:?}").into());
            };
            assert_eq!((&approval.action, &approval.grants), (&action, &grants));
            assert_eq!(session.reply(&id, &answer).await?, expected, "{tool}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_subagent_asks_under_its_name_and_goes_on_after_a_refusal() -> TestResult {
    let mut session = Session::open().await?;
    let hook = json!({"cwd": "/work", "agent_id": "a1", "agent_type": "Explore",
        "tool_name": "Bash", "tool_input": {"command": "ls"}, "permission_suggestions": []});
    let (id, request, before) = session.ask(&hook).await?;
    assert_eq!(before, [Event::Taken { through: 1 }], "its call has no row");
    assert_eq!(request.subagent.as_deref(), Some("Explore"));
    assert_eq!(request.call, None);
    assert!(!request.refusals.ends_turn && request.refusals.goes_on);
    let refusal = Answer::Refuse {
        reason: None,
        goes_on: true,
    };
    let expected = json!({"behavior": "deny", "message": DECLINED, "interrupt": false});
    assert_eq!(session.reply(&id, &refusal).await?, expected);
    Ok(())
}

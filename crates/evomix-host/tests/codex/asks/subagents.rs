use evomix_host::Event;
use evomix_protocol::{About, Answer, Approval, Refusals, Request};
use serde_json::{Value, json};

use super::{
    COMMAND, FILES, GO_ON, ONCE, RIGHTS, TOOL, ask_in, asked, command, for_the_session, line_for,
    request,
};
use crate::TestResult;
use crate::answers::say;
use crate::replay::Talk;
use crate::thread::{end_turn, notify, ready, text};

/// What EvoMix asks Codex when it does not know who a thread belongs to.
fn who_is(thread: &str) -> Value {
    json!({"id": thread, "method": "thread/read",
        "params": {"threadId": thread, "includeTurns": false}})
}

fn says(talk: &mut Talk, thread: &str, who: Value) {
    talk.receive(&json!({"id": thread, "result": {"thread": who}}).to_string());
}

fn run(talk: &mut Talk, id: u64) {
    ask_in(talk, "other", "turn-7", id, COMMAND, command("ls"));
}

/// The request for `ls` as it comes from a subagent.
fn from(name: &str) -> TestResult<Request> {
    let mut talk = ready()?;
    super::ask(&mut talk, 0, COMMAND, command("ls"));
    let approval = super::only_approval(&mut talk)?;
    Ok(Request {
        subagent: Some(name.to_owned()),
        refusals: Refusals {
            goes_on: true,
            ..Refusals::default()
        },
        ..request(Approval {
            only_subagent: true,
            ..approval
        })
    })
}

#[test]
fn a_subagent_asks_under_its_own_name() -> TestResult {
    let spawned = |path: Value| json!({"subAgent": {"thread_spawn": {"agent_path": path}}});
    for (who, name) in [
        (
            json!({"agentNickname": "Pauli", "agentRole": "explorer", "source": spawned(json!(null))}),
            "Pauli",
        ),
        // The model and its answers name it like this.
        (
            json!({"agentNickname": "Pauli", "source": spawned(json!("/root/a/look_inside"))}),
            "look_inside",
        ),
        (
            json!({"agentNickname": null, "agentRole": "explorer"}),
            "explorer",
        ),
        (json!({"agentNickname": "", "source": "vscode"}), "other"),
    ] {
        let mut talk = ready()?;
        run(&mut talk, 0);
        assert_eq!(talk.take_lines()?, [who_is("other")]);
        assert_eq!(talk.take_events(), [], "its name is missing");
        says(&mut talk, "other", who);
        assert_eq!(talk.take_events(), [asked(0, from(name)?)]);

        run(&mut talk, 1);
        assert_eq!(talk.take_events(), [asked(1, from(name)?)]);
        assert!(talk.take_lines()?.is_empty(), "the name is known");
    }
    Ok(())
}

#[test]
fn requests_that_wait_for_a_name_keep_their_order() -> TestResult {
    let mut talk = ready()?;
    run(&mut talk, 0);
    ask_in(&mut talk, "third", "turn-8", 1, COMMAND, command("ls"));
    run(&mut talk, 2);
    assert_eq!(talk.take_lines()?, [who_is("other"), who_is("third")]);

    says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
    let expected = [asked(0, from("Pauli")?), asked(2, from("Pauli")?)];
    assert_eq!(talk.take_events(), expected);
    talk.receive(r#"{"id":"third","error":{"code":-32600,"message":"no such thread"}}"#);
    assert_eq!(talk.take_events(), [asked(1, from("third")?)]);
    Ok(())
}

#[test]
fn the_answers_to_a_subagent_have_the_same_lines() -> TestResult {
    let decisions: [(Answer, &str); 3] = [
        (ONCE, "accept"),
        (for_the_session(), "acceptForSession"),
        (GO_ON, "decline"),
    ];
    for (answer, decision) in decisions {
        let mut talk = ready()?;
        run(&mut talk, 0);
        says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
        talk.take_lines()?;
        let expected = json!({"id": 0, "result": {"decision": decision}});
        assert_eq!(line_for(&mut talk, &answer)?, expected);
    }
    Ok(())
}

/// It would not start again by itself, and nobody can send it a message.
#[test]
fn a_subagent_always_goes_on_after_a_refusal() -> TestResult {
    let wanted = json!({"cwd": "/work", "permissions": {"network": {"enabled": true}}});
    let connection = json!({"networkApprovalContext": {"host": "a", "protocol": "http"}});
    let tool = json!({"serverName": "math", "mode": "form",
        "requestedSchema": {"type": "object", "properties": {}},
        "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "add"}});
    for (method, params) in [(RIGHTS, wanted), (COMMAND, connection), (TOOL, tool)] {
        let mut talk = ready()?;
        ask_in(&mut talk, "other", "turn-7", 0, method, params);
        says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
        let events = talk.take_events();
        let [Event::Asked { request, .. }] = events.as_slice() else {
            return Err(format!("{method}: {events:?}").into());
        };
        let expected = from("Pauli")?;
        assert_eq!(request.refusals, expected.refusals, "{method}");
        assert_eq!(request.subagent, expected.subagent, "{method}");
        let is_its_own =
            matches!(&request.about, About::Approval(approval) if approval.only_subagent);
        assert!(is_its_own, "{method}");
    }
    Ok(())
}

#[test]
fn a_subagent_shows_the_files_that_it_changes() -> TestResult {
    let mut talk = ready()?;
    let call = json!({"type": "fileChange", "id": "call-1", "status": "inProgress",
        "changes": [{"path": "/work/a.txt", "kind": {"type": "add"}, "diff": "one\n"}]});
    let params = json!({"threadId": "other", "turnId": "turn-7", "item": call});
    notify(&mut talk, "item/started", params);
    assert_eq!(talk.take_events(), [], "its work is left out");

    ask_in(&mut talk, "other", "turn-7", 0, FILES, json!({}));
    says(&mut talk, "other", json!({"agentNickname": "Pauli"}));

    let events = talk.take_events();
    let is_asked = matches!(events.as_slice(), [Event::Asked { request, .. }]
        if request.call.is_none() && request.subagent.as_deref() == Some("Pauli"));
    assert!(is_asked, "{events:?}");
    Ok(())
}

#[test]
fn a_request_of_a_subagent_ends_with_its_own_turn() -> TestResult {
    let mut talk = ready()?;
    run(&mut talk, 0);
    says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
    talk.take_events();

    end_turn(&mut talk, "turn-1");
    assert_eq!(talk.take_events(), [Event::Waiting], "it still waits");

    let turn = json!({"id": "turn-7", "status": "completed"});
    notify(
        &mut talk,
        "turn/completed",
        json!({"threadId": "other", "turn": turn}),
    );
    assert_eq!(talk.take_events(), [super::withdrawn::withdrawn(0)]);
    Ok(())
}

#[test]
fn nobody_hears_of_a_request_that_is_over_before_its_name_is_known() -> TestResult {
    let ends: [fn(&mut Talk); 2] = [
        |talk| super::withdrawn::resolve(talk, "other", 0),
        |talk| {
            let turn = json!({"id": "turn-7", "status": "completed"});
            let params = json!({"threadId": "other", "turn": turn});
            notify(talk, "turn/completed", params);
        },
    ];
    for (case, end) in ends.into_iter().enumerate() {
        let mut talk = ready()?;
        run(&mut talk, 0);
        end(&mut talk);
        says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
        assert_eq!(talk.take_events(), [], "case {case}");
    }
    Ok(())
}

/// Calls of different threads can have the same identifier.
#[test]
fn a_subagent_does_not_ask_for_a_call_of_codex() -> TestResult {
    let mut talk = ready()?;
    super::begin_command(&mut talk);
    talk.take_events();
    run(&mut talk, 0);
    says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
    assert_eq!(talk.take_events(), [asked(0, from("Pauli")?)]);
    Ok(())
}

#[test]
fn a_request_of_a_subagent_does_not_end_an_answer() -> TestResult {
    let mut talk = ready()?;
    say(&mut talk, "message-1", "One.");
    run(&mut talk, 0);
    says(&mut talk, "other", json!({"agentNickname": "Pauli"}));
    talk.take_events();
    say(&mut talk, "message-2", "Two.");
    assert_eq!(talk.take_events(), [text("\n\nTwo.")]);
    Ok(())
}

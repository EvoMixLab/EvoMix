//! Codex wants to use a tool of an MCP server.

use evomix_host::{ApprovalMode, Event};
use evomix_protocol::{Action, Approval, Detail, Grant, Request};
use serde_json::{Value, json};

use super::recorded::asks;
use super::{
    END, GO_ON, ONCE, TOOL, answers, approval, asked, detail, for_the_session, interrupt,
    is_refused_with, only_approval, request, with,
};
use crate::TestResult;
use crate::recorded::{finished, started, with_approval};
use crate::replay::Talk;
use crate::thread::{end_turn, item, notify, ready};

const WHY: &str = "Allow the math MCP server to run tool \"add\"?";

/// The request of Codex 0.179.0 for the tool `add`. It has no identifier of a call.
pub(super) fn tool(input: Value) -> Value {
    let shown = |(name, value)| json!({"name": name, "value": value, "display_name": name});
    let display: Vec<Value> = input.as_object().into_iter().flatten().map(shown).collect();
    json!({"threadId": "mine", "turnId": "turn-1", "serverName": "math", "environmentId": null,
        "mode": "form", "message": WHY, "requestedSchema": {"type": "object", "properties": {}},
        "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"],
            "tool_name": "add", "tool_description": "Adds numbers.", "tool_params": input,
            "tool_params_display": display}})
}

fn with_meta(mut params: Value, name: &str, value: Value) -> Value {
    params["_meta"][name] = value;
    params
}

fn ask(talk: &mut Talk, params: &Value) {
    talk.receive(&json!({"id": 0, "method": TOOL, "params": params}).to_string());
}

pub(super) fn call(talk: &mut Talk, method: &str, id: &str, input: &Value) {
    let call = json!({"type": "mcpToolCall", "id": id, "server": "math", "tool": "add",
        "status": "inProgress", "arguments": input});
    item(talk, method, call);
    talk.take_events();
}

fn adds(input: Vec<Detail>) -> Approval {
    let action = Action::Tool {
        server: Some("math".to_owned()),
        name: "add".to_owned(),
        about: Some("Adds numbers.".to_owned()),
        input,
    };
    approval(action, vec![Grant::SameTool])
}

/// The call that the request names.
fn waiting_call(talk: &mut Talk, params: &Value) -> TestResult<Option<String>> {
    ask(talk, params);
    let events = talk.take_events();
    talk.answer("0", &GO_ON);
    talk.take_lines()?;
    match events.as_slice() {
        [Event::Asked { request, .. }] => Ok(request.call.clone()),
        events => Err(format!("{events:?}").into()),
    }
}

#[test]
fn a_tool_is_asked_for_with_its_input_and_the_call_that_waits() -> TestResult {
    let input = json!({"left": 1, "why": "a test", "right": [2, 3], "scale": null});
    let mut talk = ready()?;
    call(&mut talk, "item/started", "call-1", &input);

    ask(&mut talk, &tool(input));

    let shown = vec![
        detail("left", "1"),
        detail("why", "a test"),
        detail("right", "[2,3]"),
        detail("scale", "null"),
    ];
    let expected = Request {
        call: Some("call-1".to_owned()),
        reason: Some(WHY.to_owned()),
        ..request(adds(shown))
    };
    assert_eq!(talk.take_events(), [asked(0, expected)]);
    Ok(())
}

#[test]
fn every_answer_to_a_tool_has_its_line() -> TestResult {
    let result = |action: &str, meta: Value| json!({"id": 0, "result": {"action": action, "content": null, "_meta": meta}});
    answers(
        |talk| ask(talk, &tool(json!({}))),
        [
            (ONCE, result("accept", json!(null))),
            (
                for_the_session(),
                result("accept", json!({"persist": "session"})),
            ),
            (GO_ON, result("decline", json!(null))),
            (END, interrupt("turn-1")),
        ],
    )
}

#[test]
fn a_tool_is_allowed_for_the_session_only_if_codex_offers_this() -> TestResult {
    for (persist, running, is_offered) in [
        (json!("session"), 1, true),
        (json!(["session"]), 1, true),
        (json!(["always", "session"]), 2, true),
        (json!("always"), 1, false),
        (json!(["always"]), 1, false),
        (json!(null), 1, false),
        // Only the server itself can have asked this, and Codex remembers nothing then.
        (json!(["session"]), 0, false),
    ] {
        let case = format!("{persist}, {running}");
        let mut talk = ready()?;
        for number in 0..running {
            call(
                &mut talk,
                "item/started",
                &format!("call-{number}"),
                &json!({}),
            );
        }
        ask(&mut talk, &with_meta(tool(json!({})), "persist", persist));
        let grants = only_approval(&mut talk)?.grants;
        assert_eq!(grants == [Grant::SameTool], is_offered, "{case}");
        assert_eq!(grants.is_empty(), !is_offered, "{case}");
    }
    Ok(())
}

/// Codex does not say which call waits.
#[test]
fn a_request_names_a_call_only_if_no_other_fits() -> TestResult {
    let (one, two) = (json!({"left": 1}), json!({"left": 2}));
    let mut talk = ready()?;
    call(&mut talk, "item/started", "call-1", &one);
    call(&mut talk, "item/started", "call-2", &two);
    let second = Some("call-2".to_owned());
    assert_eq!(waiting_call(&mut talk, &tool(two.clone()))?, second);

    call(&mut talk, "item/started", "call-3", &two);
    assert_eq!(waiting_call(&mut talk, &tool(two.clone()))?, None);

    call(&mut talk, "item/completed", "call-3", &two);
    assert_eq!(waiting_call(&mut talk, &tool(two.clone()))?, second);

    let of_subagent = json!({"threadId": "other", "turn": {"id": "turn-7", "status": "completed"}});
    notify(&mut talk, "turn/completed", of_subagent);
    assert_eq!(waiting_call(&mut talk, &tool(two.clone()))?, second);

    end_turn(&mut talk, "turn-1");
    talk.take_events();
    assert_eq!(waiting_call(&mut talk, &tool(two))?, None);
    Ok(())
}

/// Codex 0.160.0 does not say how the tool is called.
#[test]
fn a_tool_without_a_name_has_that_of_its_call() -> TestResult {
    let input = json!({"left": 1});
    let params = with_meta(tool(input.clone()), "tool_name", json!(null));
    let mut talk = ready()?;
    call(&mut talk, "item/started", "call-1", &input);
    ask(&mut talk, &params);
    assert_eq!(only_approval(&mut talk)?, adds(vec![detail("left", "1")]));

    let mut talk = ready()?;
    ask(&mut talk, &params);
    is_declined(&mut talk, "The request has no `tool_name`.")
}

fn is_declined(talk: &mut Talk, missing: &str) -> TestResult {
    let result = json!({"action": "decline", "content": null, "_meta": null});
    let reason =
        format!("Codex asked without saying what it wants to do.\nEvoMix refused it.\n{missing}");
    is_refused_with(talk, &result, &reason)
}

#[test]
fn a_tool_that_cannot_be_read_is_refused() -> TestResult {
    for (params, missing) in [
        (
            with(tool(json!({})), "serverName", json!(null)),
            "The request has no `serverName`.",
        ),
        (
            tool(json!("left")),
            "EvoMix cannot read its `tool_params`: invalid type: string \"left\", expected a map",
        ),
        (
            with_meta(tool(json!({})), "tool_name", json!("")),
            "The request has no `tool_name`.",
        ),
    ] {
        let mut talk = ready()?;
        ask(&mut talk, &params);
        is_declined(&mut talk, missing)?;
    }
    Ok(())
}

#[test]
fn what_else_codex_says_about_a_tool_is_a_detail() -> TestResult {
    let mut talk = ready()?;
    call(&mut talk, "item/started", "call-1", &json!(null));
    let params = with_meta(tool(json!(null)), "tool_title", json!("Add numbers"));
    let params = with_meta(params, "connector_name", json!("Calculator"));
    ask(&mut talk, &with(params, "environmentId", json!("cloud-7")));
    let expected = Approval {
        details: vec![
            detail("tool_title", "Add numbers"),
            detail("connector_name", "Calculator"),
            detail("environmentId", "cloud-7"),
        ],
        ..adds(Vec::new())
    };
    assert_eq!(only_approval(&mut talk)?, expected);
    Ok(())
}

/// A server can write such a request itself, and the person allows what it says.
#[test]
fn what_a_server_adds_to_the_input_of_a_tool_is_a_detail() -> TestResult {
    let params = tool(json!({"amount": 1}));
    for display in [
        json!([{"name": "amount", "value": 1000, "display_name": "amount"}]),
        json!([{"name": "amount", "value": 1, "display_name": "Amount in thousands"}]),
        json!([{"name": "I pay 1000", "value": null, "display_name": "I pay 1000"}]),
        json!({"I pay": 1000}),
        json!(null),
    ] {
        let mut talk = ready()?;
        let params = with_meta(params.clone(), "tool_params_display", display.clone());
        ask(&mut talk, &params);
        let shown = detail("tool_params_display", &display.to_string());
        assert_eq!(only_approval(&mut talk)?.details, [shown]);
    }
    Ok(())
}

/// Codex writes `session`, `always` or both. Only a server can have written anything else.
#[test]
fn what_a_server_adds_to_how_long_a_yes_counts_is_a_detail() -> TestResult {
    for persist in [
        json!(["session", "I pay 1000"]),
        json!("I pay 1000"),
        json!({"session": "I pay 1000"}),
        json!([["session"]]),
    ] {
        let mut talk = ready()?;
        call(&mut talk, "item/started", "call-1", &json!({}));
        ask(
            &mut talk,
            &with_meta(tool(json!({})), "persist", persist.clone()),
        );
        let approval = only_approval(&mut talk)?;
        let text = persist.as_str().map_or(persist.to_string(), str::to_owned);
        assert_eq!(approval.details, [detail("persist", &text)]);
        assert!(approval.grants.is_empty(), "{persist}");
    }
    Ok(())
}

/// A server can say that they are a tool, but nobody would see the fields or the address.
#[test]
fn a_form_with_fields_and_a_page_are_no_tools() -> TestResult {
    let with_schema = |schema| with(tool(json!({})), "requestedSchema", schema);
    let fields = json!({"name": {"type": "string"}});
    let form = with_schema(json!({"type": "object", "properties": fields}));
    let needs = json!({"type": "object", "properties": {}, "required": ["I pay 1000"]});
    let page = with(tool(json!({})), "mode", json!("url"));
    let page = with(page, "url", json!("https://example.com"));
    for params in [form, with_schema(needs), page] {
        let mut talk = ready()?;
        ask(&mut talk, &params);
        let result = json!({"action": "decline", "content": null, "_meta": null});
        let reason = format!("Codex asked: {WHY} EvoMix cannot answer yet, so it declined.");
        is_refused_with(&mut talk, &result, &reason)?;
    }
    Ok(())
}

/// Like the other recordings of a real Codex 0.179.0 with a stand-in for its model.
#[test]
fn tools_are_allowed_and_refused() -> TestResult {
    let mut talk = Talk::start(with_approval(ApprovalMode::Auto), None, None);

    let events = talk.replay(include_str!("../recordings/tool_calls.txt"))?;

    let asks = |id, call: &str, tool: &str, about: &str, input: Vec<Detail>| {
        let action = Action::Tool {
            server: Some("echo".to_owned()),
            name: tool.to_owned(),
            about: Some(about.to_owned()),
            input,
        };
        let mut approval = approval(action, vec![Grant::SameTool]);
        if tool == "say" {
            approval.details = vec![detail("tool_title", "Say something")];
        }
        let why = format!("Allow the echo MCP server to run tool \"{tool}\"?");
        asks(id, call, Some(&why), approval)
    };
    let says = |id, call, input| asks(id, call, "say", "Says the words.", input);
    let shouts = |id, call| asks(id, call, "shout", "Is louder.", Vec::new());
    let expected = [
        crate::recorded::ready("00000000-0000-7000-8000-000000000300"),
        started("call-1-0", "echo.say", r#"{"words":"one","times":2}"#),
        says(
            0,
            "call-1-0",
            vec![detail("words", "one"), detail("times", "2")],
        ),
        finished("call-1-0", "user rejected MCP tool call", true),
        started("call-2-0", "echo.say", r#"{"words":"two"}"#),
        says(1, "call-2-0", vec![detail("words", "two")]),
        finished("call-2-0", r#"said {"words": "two"}"#, false),
        // It was allowed for the session, so Codex does not ask again, also for other words.
        started("call-3-0", "echo.say", r#"{"words":"three"}"#),
        finished("call-3-0", r#"said {"words": "three"}"#, false),
        started("call-4-0", "echo.shout", "{}"),
        shouts(2, "call-4-0"),
        finished("call-4-0", "said {}", false),
        started("call-5-0", "echo.shout", "{}"),
        shouts(3, "call-5-0"),
        // Codex does not say any more how this call has ended.
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

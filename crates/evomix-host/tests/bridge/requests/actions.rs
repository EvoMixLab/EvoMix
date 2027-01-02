//! What the person sees of a tool and its input.

use evomix_protocol::{About, Action, Refusals, Request};
use serde_json::json;

use super::{
    approval, asked, bash, detail, from_subagent, permission, request, shown, shown_approval,
    terminal_question,
};
use crate::TestResult;
use crate::talk::{ready, tool_call};

fn command(command: &str) -> Action {
    Action::Command {
        command: command.to_owned(),
        folder: "/work/client".to_owned(),
        shell: None,
        rights: Vec::new(),
    }
}

/// The folder is the one in which Claude Code works, which can be another one than that of the session.
#[test]
fn a_command_is_asked_for_with_its_folder_and_its_call() -> TestResult {
    let mut talk = ready()?;
    talk.update(tool_call("t1", "Bash", json!({"command": "rm -rf build"})));
    talk.take_events();

    talk.receive(bash("rm -rf build"));

    let expected = Request {
        call: Some("t1".to_owned()),
        ..request(approval(command("rm -rf build"), Vec::new()))
    };
    assert_eq!(talk.take_events(), [asked(expected)]);
    assert!(talk.take_lines()?.is_empty(), "nobody has decided yet");
    Ok(())
}

#[test]
fn what_else_belongs_to_a_command_is_a_detail() -> TestResult {
    let input = json!({"command": "make", "description": "Build it", "timeout": 600_000,
        "run_in_background": true, "dangerouslyDisableSandbox": true, "new_field": [1]});
    let details = vec![
        detail("description", "Build it"),
        detail("timeout", "600000"),
        detail("run_in_background", "true"),
        detail("dangerouslyDisableSandbox", "true"),
        detail("new_field", "[1]"),
    ];
    let seen = shown_approval(permission("Bash", input))?;
    assert_eq!(seen, approval(command("make"), details));
    Ok(())
}

#[test]
fn a_flag_that_is_off_is_no_detail() -> TestResult {
    let input = json!({"command": "make", "run_in_background": false,
        "dangerouslyDisableSandbox": false});
    let seen = shown_approval(permission("Bash", input))?;
    assert_eq!(seen, approval(command("make"), Vec::new()));
    Ok(())
}

/// The server says which file or folder that really is. What Claude Code calls it is only there if that is
/// something else, such as a link.
#[test]
fn reading_has_its_place_and_what_it_looks_for() -> TestResult {
    let key = "/home/me/.ssh/id_rsa";
    let link = "/work/client/notes.txt";
    let cases = [
        (
            "Read",
            json!({"file_path": "/etc/hosts", "offset": 10, "limit": 5}),
            "/etc/hosts",
            vec![detail("offset", "10"), detail("limit", "5")],
        ),
        (
            "Read",
            json!({ "file_path": link }),
            key,
            vec![detail("file_path", link)],
        ),
        (
            "Glob",
            json!({"pattern": "**/*.pem", "path": "/home"}),
            "/home",
            vec![detail("pattern", "**/*.pem")],
        ),
        (
            "Grep",
            json!({"pattern": "token", "path": "src", "-i": true}),
            "/work/client/src",
            vec![
                detail("pattern", "token"),
                detail("path", "src"),
                detail("-i", "true"),
            ],
        ),
        (
            "Glob",
            json!({"pattern": "*.ts"}),
            "/work/client",
            vec![detail("pattern", "*.ts")],
        ),
    ];
    for (tool, input, place, details) in cases {
        let mut wanted = permission(tool, input);
        wanted["params"]["_meta"]["evomix/reads"] = json!(place);
        let expected = approval(Action::Read(place.to_owned()), details);
        assert_eq!(shown_approval(wanted)?, expected);
    }
    Ok(())
}

/// Then Claude Code leaves the folder aside.
#[test]
fn a_pattern_with_its_own_place_is_the_place() -> TestResult {
    let pattern = "/etc/**/*.pem";
    let seen = shown_approval(permission(
        "Glob",
        json!({"pattern": pattern, "path": "src"}),
    ))?;
    let expected = approval(
        Action::Read(pattern.to_owned()),
        vec![detail("path", "src")],
    );
    assert_eq!(seen, expected);
    Ok(())
}

#[test]
fn a_web_page_has_its_address_and_the_question_to_it() -> TestResult {
    let input = json!({"url": "https://example.com/a", "prompt": "What is new?"});
    let fetch = Action::Fetch {
        address: "https://example.com/a".to_owned(),
    };
    let expected = approval(fetch, vec![detail("prompt", "What is new?")]);
    assert_eq!(shown_approval(permission("WebFetch", input))?, expected);
    Ok(())
}

#[test]
fn a_plan_has_its_text_and_its_file() -> TestResult {
    let input = json!({"plan": "# Plan\n1. Build", "planFilePath": "/home/plans/a.md",
        "allowedPrompts": [{"tool": "Bash", "prompt": "run tests"}]});
    let plan = Action::Plan {
        text: "# Plan\n1. Build".to_owned(),
        file: Some("/home/plans/a.md".to_owned()),
    };
    let allowed = detail(
        "allowedPrompts",
        r#"[{"tool":"Bash","prompt":"run tests"}]"#,
    );
    let seen = shown_approval(permission("ExitPlanMode", input))?;
    assert_eq!(seen, approval(plan, vec![allowed]));
    Ok(())
}

fn tool(server: Option<&str>, name: &str, input: &[(&str, &str)]) -> Action {
    Action::Tool {
        server: server.map(str::to_owned),
        name: name.to_owned(),
        about: None,
        input: input
            .iter()
            .map(|(name, value)| detail(name, value))
            .collect(),
    }
}

#[test]
fn any_other_tool_has_its_folder_and_every_field() -> TestResult {
    let cases = [
        (
            "WebSearch",
            json!({"query": "rust", "blocked_domains": null, "new_flag": false}),
            vec![
                ("query", "rust"),
                ("blocked_domains", "null"),
                ("new_flag", "false"),
            ],
        ),
        (
            "NotebookEdit",
            json!({"notebook_path": "/work/a.ipynb", "new_source": "x"}),
            vec![("notebook_path", "/work/a.ipynb"), ("new_source", "x")],
        ),
        (
            "Monitor",
            json!({"command": "rm -rf build"}),
            vec![("command", "rm -rf build")],
        ),
        ("mcp__github__create_issue", json!({}), vec![]),
    ];
    for (name, input, fields) in cases {
        let seen = shown_approval(permission(name, input))?;
        let folder = vec![detail("cwd", "/work/client")];
        assert_eq!(seen, approval(tool(None, name, &fields), folder), "{name}");
    }
    Ok(())
}

/// The name of a tool does not say where that of its server ends, so Claude Code names the server.
#[test]
fn a_tool_of_a_server_has_this_server() -> TestResult {
    for (server, name, own_name) in [
        ("github", "mcp__github__create_issue", "create_issue"),
        ("reports__v2", "mcp__reports__v2__create", "create"),
        (
            "Acme Inc. Reports",
            "mcp__Acme_Inc__Reports__create",
            "create",
        ),
        ("mail", "mcp__my_mail__send", "mcp__my_mail__send"),
    ] {
        let mut wanted = permission(name, json!({"title": "Bug", "body": null}));
        let meta = &mut wanted["params"]["_meta"];
        meta["evomix/mcpServer"] = json!({"name": server, "source": "project"});
        let fields = [("title", "Bug"), ("body", "null")];
        let action = tool(Some(server), own_name, &fields);
        let expected = approval(action, vec![detail("source", "project")]);
        assert_eq!(shown_approval(wanted)?, expected);
    }
    Ok(())
}

#[test]
fn a_subagent_has_its_name_and_always_goes_on() -> TestResult {
    let expected = Request {
        subagent: Some("Explore".to_owned()),
        refusals: Refusals {
            ends_turn: false,
            goes_on: true,
            with_reason: true,
        },
        ..request(approval(command("ls"), Vec::new()))
    };
    assert_eq!(shown(from_subagent(bash("ls")))?, expected);
    Ok(())
}

#[test]
fn a_question_of_the_terminal_takes_no_answer() -> TestResult {
    let expected = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals::default(),
        about: About::Terminal,
    };
    assert_eq!(shown(terminal_question())?, expected);
    Ok(())
}

/// Only the offered ways to refuse reach the person.
#[test]
fn a_way_to_refuse_that_is_not_offered_is_not_there() -> TestResult {
    let mut wanted = bash("ls");
    if let Some(options) = wanted["params"]["options"].as_array_mut() {
        options.retain(|option| option["optionId"] != "reject-with-reason");
    }
    let refusals = shown(wanted)?.refusals;
    let expected = Refusals {
        ends_turn: true,
        goes_on: true,
        with_reason: false,
    };
    assert_eq!(refusals, expected);
    Ok(())
}

//! What a person can allow for the session: the permission that Claude Code suggests.

use evomix_protocol::{About, Answer, Grant};
use serde_json::{Value, json};

use super::{bash, edits, folders, offering, only_request, permission, shown_approval};
use crate::TestResult;
use crate::talk::ready;

/// The same request with these rules for the session.
fn with_rules(request: Value, rules: Value) -> Value {
    with_suggestion(
        request,
        json!([{"type": "addRules", "rules": rules, "behavior": "allow", "destination": "session"}]),
    )
}

fn with_suggestion(request: Value, suggestion: Value) -> Value {
    offering(request, "allow-session", suggestion)
}

fn rule(tool: &str, content: &str) -> Value {
    json!({"toolName": tool, "ruleContent": content})
}

fn rules(texts: &[&str]) -> Vec<Grant> {
    let texts = texts.iter().map(|text| (*text).to_owned());
    vec![Grant::Rules(texts.collect())]
}

fn grants(tool: &str, input: &Value, suggested: Value) -> TestResult<Vec<Grant>> {
    let request = with_rules(permission(tool, input.clone()), suggested);
    Ok(shown_approval(request)?.grants)
}

#[test]
fn without_a_suggestion_there_is_nothing_for_the_session() -> TestResult {
    let request = permission("Bash", json!({"command": "make"}));
    assert_eq!(shown_approval(request)?.grants, []);
    Ok(())
}

#[test]
fn only_exactly_the_same_command_is_put_into_words() -> TestResult {
    let input = json!({"command": "npm test"});
    let same = json!([rule("Bash", "npm test")]);
    let words = vec![Grant::SameCommand { folder: None }];
    assert_eq!(grants("Bash", &input, same)?, words);

    let others = [
        (json!([rule("Bash", "npm *")]), &["Bash(npm *)"][..]),
        (json!([rule("Bash", "npm  test")]), &["Bash(npm  test)"]),
        (json!([rule("Bash", "npm test ")]), &["Bash(npm test )"]),
        (json!([rule("Read", "npm test")]), &["Read(npm test)"]),
        (json!([{"toolName": "Bash"}]), &["Bash"]),
        (
            json!([rule("Bash", "npm test"), rule("Bash", "npm run *")]),
            &["Bash(npm test)", "Bash(npm run *)"],
        ),
    ];
    for (suggested, texts) in others {
        assert_eq!(grants("Bash", &input, suggested)?, rules(texts));
    }
    Ok(())
}

/// For Claude Code the `*` of the command stands for any text, so more than this command is allowed.
#[test]
fn a_command_with_a_star_shows_its_rule() -> TestResult {
    let input = json!({"command": "rm *.log"});
    let suggested = json!([rule("Bash", "rm *.log")]);
    assert_eq!(
        grants("Bash", &input, suggested)?,
        rules(&["Bash(rm *.log)"])
    );
    Ok(())
}

#[test]
fn a_whole_tool_is_put_into_words() -> TestResult {
    let tool = "mcp__github__create_issue";
    let whole = json!([{ "toolName": tool }]);
    assert_eq!(grants(tool, &json!({}), whole)?, [Grant::SameTool]);

    let server = json!([{"toolName": "mcp__github"}]);
    assert_eq!(grants(tool, &json!({}), server)?, rules(&["mcp__github"]));
    let some = json!([rule(tool, "title:a")]);
    let text = "mcp__github__create_issue(title:a)";
    assert_eq!(grants(tool, &json!({}), some)?, rules(&[text]));
    Ok(())
}

/// Claude Code also goes by where a link leads, so it would ask for the same file again.
#[test]
fn a_folder_without_the_file_behind_a_link_is_not_offered() -> TestResult {
    let of_link = rule("Read", "//work/client/**");
    let of_file = rule("Read", "//home/notes/**");
    let both = rules(&["Read(//work/client/**)", "Read(//home/notes/**)"]);
    let cases = [
        (json!([of_link]), vec![]),
        (json!([of_link, of_file]), both),
    ];
    for (suggested, offered) in cases {
        let link = permission("Read", json!({"file_path": "/work/client/link"}));
        let mut request = with_rules(link, suggested);
        request["params"]["_meta"]["evomix/reads"] = json!("/home/notes/a.md");
        assert_eq!(shown_approval(request)?.grants, offered);
    }
    Ok(())
}

#[test]
fn a_folder_to_read_is_put_into_words() -> TestResult {
    let input = json!({"file_path": "/home/notes/a.md"});
    let folder = json!([rule("Read", "//home/notes/**")]);
    let words = vec![Grant::Folders(vec!["/home/notes".to_owned()])];
    assert_eq!(grants("Read", &input, folder)?, words);

    for content in [
        "//**",
        "//home/*/**",
        "//home/note?/**",
        "//home/[ab]/**",
        "//home/a\\*b/**",
        "/home/notes/**",
        "~/notes/**",
        "//home/notes/*",
        "//home/notes",
    ] {
        let suggested = json!([rule("Read", content)]);
        let text = format!("Read({content})");
        assert_eq!(grants("Read", &input, suggested)?, rules(&[&text]));
    }
    Ok(())
}

#[test]
fn a_web_site_is_put_into_words_if_the_address_belongs_to_it() -> TestResult {
    for address in ["https://example.com/a?b#c", "http://Example.com"] {
        let input = json!({"url": address, "prompt": "x"});
        let suggested = json!([rule("WebFetch", "domain:example.com")]);
        let seen = grants("WebFetch", &input, suggested)?;
        assert_eq!(seen, [Grant::SameAddress], "{address}");
    }

    let others = [
        ("https://example.com/", "domain:*.example.com"),
        ("https://example.com/", "domain:*"),
        ("https://example.com/", "domain:example.org"),
        ("https://example.com/", "example.com"),
        ("http://example.com:8080/", "domain:example.com"),
        ("https://example.com@example.org/", "domain:example.com"),
        ("https://example.com:x@example.org/", "domain:example.com"),
        ("https://example.com\\@example.org/", "domain:example.com"),
        ("https://[::1]/", "domain:[::1]"),
        ("ftp://example.com/", "domain:example.com"),
        ("https:///example.com", "domain:"),
    ];
    for (address, content) in others {
        let input = json!({"url": address, "prompt": "x"});
        let suggested = json!([rule("WebFetch", content)]);
        let text = format!("WebFetch({content})");
        let seen = grants("WebFetch", &input, suggested)?;
        assert_eq!(seen, rules(&[&text]), "{address}");
    }
    Ok(())
}

/// Several suggestions are one permission, so the person sees all their rules.
#[test]
fn several_suggestions_are_one_permission() -> TestResult {
    let add = |content: &str| {
        json!({"type": "addRules", "rules": [rule("Bash", content)], "behavior": "allow",
            "destination": "session"})
    };
    let request = permission("Bash", json!({"command": "a && b"}));
    let request = with_suggestion(request, json!([add("a"), add("b")]));
    assert_eq!(
        shown_approval(request)?.grants,
        rules(&["Bash(a)", "Bash(b)"])
    );
    Ok(())
}

/// Nobody can allow what EvoMix cannot show in full.
#[test]
fn a_suggestion_that_cannot_be_read_is_not_offered() -> TestResult {
    let strange = [
        json!([{"ruleContent": "ls"}]),
        json!([{"toolName": "Bash", "ruleContent": "ls", "except": "x"}]),
        json!([{"toolName": "Bash", "ruleContent": 7}]),
        json!([]),
        json!("Bash(ls)"),
    ];
    for suggested in strange {
        let input = json!({"command": "ls"});
        assert_eq!(
            grants("Bash", &input, suggested.clone())?,
            [],
            "{suggested}"
        );
    }
    let request = permission("Bash", json!({"command": "ls"}));
    let request = with_suggestion(request, Value::Null);
    assert_eq!(shown_approval(request)?.grants, []);
    Ok(())
}

/// All changes to files in these folders.
fn changes(folders: &[&str]) -> Grant {
    let commands = ["mkdir", "touch", "rm", "rmdir", "mv", "cp", "sed"];
    Grant::FileChanges {
        folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
        commands: commands.map(str::to_owned).to_vec(),
    }
}

fn more_folders(folders: &[&str]) -> Grant {
    Grant::MoreFolders(folders.iter().map(|folder| (*folder).to_owned()).collect())
}

#[test]
fn all_changes_and_a_folder_are_offered_besides_the_rules() -> TestResult {
    let request = with_rules(
        bash("mkdir /home/a && npm test"),
        json!([rule("Bash", "npm test")]),
    );
    let request = offering(request, "allow-edits", edits());
    let request = offering(request, "allow-folder", folders(&["/home", "/home/a"]));
    let expected = [
        Grant::Rules(vec!["Bash(npm test)".to_owned()]),
        changes(&["/work"]),
        more_folders(&["/home", "/home/a"]),
    ];
    assert_eq!(shown_approval(request)?.grants, expected);

    let plan = permission("ExitPlanMode", json!({"plan": "a"}));
    let seen = shown_approval(offering(plan, "allow-edits", edits()))?.grants;
    assert_eq!(seen, [changes(&["/work"])]);
    Ok(())
}

/// In the mode that allows all changes, Claude Code also changes files in the folders that were added.
#[test]
fn all_changes_to_files_name_every_folder_that_was_added() -> TestResult {
    let mut talk = ready()?;
    let write = || {
        let input = json!({"file_path": "/home/a", "content": "a"});
        offering(permission("Write", input), "allow-edits", edits())
    };
    // Two that are open at once can offer the same folder.
    for id in ["p2", "p3"] {
        let mut request = offering(write(), "allow-folder", folders(&["/home"]));
        request["id"] = json!(id);
        talk.receive(request);
        assert_eq!(talk.take_events().len(), 1);
    }
    for id in ["p2", "p3"] {
        talk.decide(&json!(id).to_string(), &Answer::Allow { grants: vec![1] });
    }
    talk.take_lines()?;

    talk.receive(write());
    let About::Approval(approval) = only_request(&mut talk)?.about else {
        return Err("something to allow".into());
    };
    assert_eq!(approval.grants, [changes(&["/work", "/home"])]);
    Ok(())
}

/// The same request from Claude Code that works in the folder `work`, and has gone to `current` with `cd`.
fn in_worktree(mut request: Value, work: &str, current: &str) -> Value {
    request["params"]["_meta"]["evomix/workFolder"] = json!(work);
    request["params"]["_meta"]["evomix/cwd"] = json!(current);
    request
}

/// In a worktree, the permission counts there. Claude Code goes back to the folder of the session later.
#[test]
fn all_changes_to_files_name_the_worktree_in_which_claude_code_works() -> TestResult {
    for (work, current, named) in [
        ("/work", "/work/client", &["/work"][..]),
        ("/worktree", "/worktree/client", &["/work", "/worktree"]),
        ("/work/.claude/worktrees/a", "/work/client", &["/work"]),
        // A subagent with a worktree of its own.
        ("/work", "/own", &["/work", "/own"]),
        ("/worktree", "/own", &["/work", "/worktree", "/own"]),
    ] {
        let write = permission("Write", json!({"file_path": "/a", "content": "a"}));
        let request = offering(write, "allow-edits", edits());
        let grants = shown_approval(in_worktree(request, work, current))?.grants;
        assert_eq!(grants, [changes(named)], "{work} {current}");
    }
    Ok(())
}

/// A folder in the worktree changes nothing now, but it still counts after Claude Code has gone back. The folder of
/// the session does not count until then.
#[test]
fn a_folder_in_the_worktree_is_only_offered_together_with_another() -> TestResult {
    let mixed = ["/worktree/a", "/home", "/work/a"];
    for (suggested, offered) in [
        (&["/worktree"][..], vec![]),
        (&["/work/a"], vec![more_folders(&["/work/a"])]),
        (&mixed, vec![more_folders(&mixed)]),
    ] {
        let request = offering(bash("touch ../a"), "allow-folder", folders(suggested));
        let request = in_worktree(request, "/worktree", "/worktree/client");
        assert_eq!(shown_approval(request)?.grants, offered, "{suggested:?}");
    }
    Ok(())
}

/// Claude Code suggests the folder of the session for commands such as `touch a`, where it changes nothing.
#[test]
fn only_a_folder_that_is_new_is_offered() -> TestResult {
    let cases = [
        (&["/work"][..], vec![]),
        (&["/work/client", "/work/"], vec![]),
        (&["/workshop"], vec![more_folders(&["/workshop"])]),
        (&["/"], vec![more_folders(&["/"])]),
        // A linked folder, and where it leads.
        (
            &["/work/notes", "/home/notes"],
            vec![more_folders(&["/home/notes"])],
        ),
    ];
    for (suggested, offered) in cases {
        let request = offering(bash("touch a"), "allow-folder", folders(suggested));
        assert_eq!(shown_approval(request)?.grants, offered, "{suggested:?}");
    }
    Ok(())
}

/// EvoMix would say something else than what Claude Code gets.
#[test]
fn another_mode_or_place_is_not_offered() -> TestResult {
    let all =
        |mode: &str, place: &str| json!([{"type": "setMode", "mode": mode, "destination": place}]);
    let add = |place: &str, paths: Value| json!([{"type": "addDirectories", "directories": paths, "destination": place}]);
    let cases = [
        ("allow-edits", all("bypassPermissions", "session")),
        ("allow-edits", all("acceptEdits", "userSettings")),
        ("allow-edits", json!([edits()[0], folders(&["/"])[0]])),
        ("allow-edits", json!([])),
        ("allow-folder", add("localSettings", json!(["/home"]))),
        ("allow-folder", add("session", json!([]))),
        ("allow-folder", add("session", json!(["/home", 7]))),
        ("allow-folder", json!([folders(&["/home"])[0], edits()[0]])),
        ("allow-folder", json!([])),
        ("allow-all", edits()),
    ];
    for (option, suggestion) in cases {
        let request = offering(bash("mkdir a"), option, suggestion.clone());
        assert_eq!(
            shown_approval(request)?.grants,
            [],
            "{option}: {suggestion}"
        );
    }
    Ok(())
}

//! What a person has chosen for Codex, and what Codex tells that it works with.

use evomix_host::UsedMode::{Known, Own};
use evomix_host::{Choices, Counts, Event, Mode, UsedMode, Uses};
use serde_json::{Value, json};

use crate::TestResult;
use crate::replay::Talk;
use crate::thread::{accept, end_turn, notify, ready, start_turn};

fn choices(mode: Mode, model: &str, effort: &str) -> Choices {
    Choices {
        mode: Some(mode),
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
    }
}

fn uses(mode: Mode, model: &str, effort: Option<&str>) -> Uses {
    Uses {
        mode: Some(Known(mode)),
        model: Some(model.to_owned()),
        effort: effort.map(ToOwned::to_owned),
    }
}

/// Fails if Codex has reported an error in this recording.
fn replay(talk: &mut Talk, recording: &str) -> TestResult {
    let events = talk.replay(recording)?;
    let failed = events.iter().any(|event| matches!(event, Event::Failed(_)));
    assert!(!failed, "{events:?}");
    Ok(())
}

#[test]
fn another_model_and_effort_count_from_the_next_turn_on() -> TestResult {
    let mut talk = Talk::start(None, choices(Mode::Auto, "example-model", "low"));

    replay(&mut talk, include_str!("recordings/choices.txt"))?;

    let told = [
        uses(Mode::Auto, "example-model", None),
        uses(Mode::Auto, "example-model", Some("low")),
        uses(Mode::Auto, "other-model", Some("high")),
    ];
    assert_eq!(talk.uses, told);
    Ok(())
}

#[test]
fn another_mode_counts_when_the_thread_resumes() -> TestResult {
    let thread = "00000000-0000-7000-8000-000000000101";
    let chosen = choices(Mode::FullAccess, "other-model", "high");
    let mut talk = Talk::start(Some(thread), chosen);

    replay(&mut talk, include_str!("recordings/mode.txt"))?;

    let told = [
        uses(Mode::FullAccess, "other-model", None),
        uses(Mode::FullAccess, "other-model", Some("high")),
    ];
    assert_eq!(talk.uses, told);
    Ok(())
}

/// The host stores no such mode. Without this, Codex would work in one that nobody has chosen.
#[test]
fn a_mode_of_another_agent_ends_the_start() -> TestResult {
    for (earlier, words) in [
        (
            None,
            "cannot start a session.\nFix the cause, and then send the message again.",
        ),
        (
            Some("earlier"),
            "cannot go on with this session.\nSend the message again, or start a new session.",
        ),
    ] {
        let mut talk = Talk::start(earlier, choices(Mode::Plan, "example-model", "low"));
        talk.take_lines()?;

        talk.receive(r#"{"id":1,"result":{}}"#);

        let failed = Event::Failed(format!("Codex {words}\nCodex has no mode plan."));
        assert_eq!(talk.take_events(), [failed, Event::Waiting]);
        assert_eq!(talk.take_lines()?, Vec::<Value>::new());
        assert!(talk.start_again);
    }
    Ok(())
}

/// It tells them before it has accepted the text, and only if the client has asked for that.
#[test]
fn codex_can_tell_its_settings_by_itself() -> TestResult {
    let mut talk = Talk::start(None, choices(Mode::ReadOnly, "example-model", "low"));

    replay(&mut talk, include_str!("recordings/settings.txt"))?;

    let told = [
        uses(Mode::ReadOnly, "example-model", None),
        uses(Mode::ReadOnly, "example-model", Some("low")),
        uses(Mode::ReadOnly, "other-model", Some("high")),
    ];
    assert_eq!(talk.uses, told);
    Ok(())
}

#[test]
fn another_model_can_give_one_answer() -> TestResult {
    let chosen = Choices {
        model: Some("example-model".to_owned()),
        ..Choices::default()
    };
    let mut talk = Talk::start(None, chosen);

    replay(&mut talk, include_str!("recordings/rerouted.txt"))?;

    let models = ["example-model", "other-model", "example-model"];
    let told = models.map(|model| uses(Mode::ReadOnly, model, None));
    assert_eq!(talk.uses, told);
    Ok(())
}

/// It can begin a turn by itself, and think for a long time before it says anything.
#[test]
fn codex_is_at_work_as_long_as_a_turn_runs() -> TestResult {
    let mut talk = ready()?;
    assert!(!talk.is_at_work());

    start_turn(&mut talk, "turn-1");

    assert!(talk.is_at_work());
    assert_eq!(talk.take_events(), []);
    end_turn(&mut talk, "turn-1");
    assert!(!talk.is_at_work());
    Ok(())
}

/// When Codex asks, what its sandbox allows, and whom it asks. Only three combinations are modes.
const MODES: [(&str, &str, &str, UsedMode); 13] = [
    ("on-request", "readOnly", "user", Known(Mode::ReadOnly)),
    ("on-request", "workspaceWrite", "user", Known(Mode::Auto)),
    ("never", "dangerFullAccess", "user", Known(Mode::FullAccess)),
    // Nobody can say who decides then.
    ("on-request", "workspaceWrite", "", Own),
    // Another agent of Codex decides.
    ("on-request", "readOnly", "auto_review", Own),
    ("on-request", "workspaceWrite", "auto_review", Own),
    ("never", "dangerFullAccess", "guardian_subagent", Own),
    ("never", "readOnly", "user", Own),
    ("never", "workspaceWrite", "user", Own),
    ("on-request", "dangerFullAccess", "user", Own),
    ("untrusted", "workspaceWrite", "user", Own),
    ("on-request", "externalSandbox", "user", Own),
    // An object with more settings stands in the place of the name.
    ("granular", "workspaceWrite", "user", Own),
];

#[test]
fn three_combinations_of_settings_are_modes() -> TestResult {
    for (policy, sandbox, reviewer, mode) in MODES {
        let policy = match policy {
            "granular" => json!({"granular": {"sandbox_approval": true, "rules": true}}),
            name => json!(name),
        };
        let reviewer = (!reviewer.is_empty()).then_some(reviewer);
        let case = format!("{policy}, {sandbox}, {reviewer:?}");
        let mut settings = json!({"approvalPolicy": policy, "approvalsReviewer": reviewer});

        let mut talk = Talk::start(None, Choices::default());
        talk.receive(r#"{"id":1,"result":{}}"#);
        let mut answer = settings.clone();
        answer["thread"] = json!({"id": "mine"});
        answer["sandbox"] = json!({ "type": sandbox });
        talk.receive(&json!({"id": 2, "result": answer}).to_string());
        let told = Uses {
            mode: Some(mode),
            ..Uses::default()
        };
        assert_eq!(talk.uses.first(), Some(&told), "{case}");

        let mut talk = ready()?;
        settings["sandboxPolicy"] = json!({ "type": sandbox });
        let params = json!({"threadId": "mine", "threadSettings": settings});
        notify(&mut talk, "thread/settings/updated", params);
        assert_eq!(talk.uses, [told], "{case}");
    }
    Ok(())
}

/// Codex then names the sandbox that comes closest, which allows something else. Its own profiles begin with
/// a colon.
#[test]
fn a_permission_profile_of_the_person_is_no_mode() -> TestResult {
    let own = json!({"id": "mine", "extends": ":workspace"});
    let built_in = json!({"id": ":workspace", "extends": null});
    for (profile, mode) in [
        (own, Own),
        (built_in, Known(Mode::Auto)),
        (Value::Null, Known(Mode::Auto)),
    ] {
        let settings = json!({"approvalPolicy": "on-request", "approvalsReviewer": "user",
            "sandboxPolicy": {"type": "workspaceWrite"}, "activePermissionProfile": profile});
        let mut talk = ready()?;
        let params = json!({"threadId": "mine", "threadSettings": settings});
        notify(&mut talk, "thread/settings/updated", params);

        let told = Uses {
            mode: Some(mode),
            ..Uses::default()
        };
        assert_eq!(talk.uses, [told], "{profile}");
    }
    Ok(())
}

/// The list forgets what was told as soon as a message goes out after a choice.
#[test]
fn everything_is_told_again_after_a_choice() -> TestResult {
    let mut talk = ready()?;
    let settings = json!({"model": "small", "effort": "low", "approvalPolicy": "on-request",
        "approvalsReviewer": "user", "sandboxPolicy": {"type": "workspaceWrite"}});
    let params = json!({"threadId": "mine", "threadSettings": settings});
    notify(&mut talk, "thread/settings/updated", params);
    let params = json!({"threadId": "mine", "fromModel": "small", "toModel": "other"});
    notify(&mut talk, "model/rerouted", params);
    let told = uses(Mode::Auto, "other", Some("low"));
    assert_eq!(talk.uses.last(), Some(&told));
    talk.uses.clear();

    // It is the one that answers already.
    let chosen = choices(Mode::Auto, "other", "low");
    assert_eq!(talk.choose(&chosen), Counts::WithNextText);
    talk.send("one");
    accept(&mut talk, 3, "turn-1");

    assert_eq!(talk.uses, [told]);
    Ok(())
}

#[test]
fn what_sub_agents_work_with_is_left_out() -> TestResult {
    let mut talk = ready()?;
    talk.send("one");
    accept(&mut talk, 3, "turn-1");
    start_turn(&mut talk, "turn-1");

    let settings = json!({"model": "small", "effort": "low", "approvalPolicy": "never",
        "approvalsReviewer": "user", "sandboxPolicy": {"type": "readOnly"}});
    for (method, mut params) in [
        (
            "thread/settings/updated",
            json!({ "threadSettings": settings }),
        ),
        (
            "model/rerouted",
            json!({"fromModel": "small", "toModel": "other"}),
        ),
    ] {
        params["threadId"] = json!("other");
        notify(&mut talk, method, params);
    }

    assert_eq!(talk.uses, []);
    Ok(())
}

/// Codex names a mode only when it opens a thread, and takes the rest with each text.
#[test]
fn a_choice_counts_from_the_next_text_or_the_next_start_on() -> TestResult {
    let chosen = choices(Mode::Auto, "small", "low");
    let mut talk = Talk::start(None, chosen.clone());
    talk.receive(r#"{"id":1,"result":{}}"#);
    let answer = |policy: &str, sandbox: &str| {
        json!({"thread": {"id": "mine"}, "model": "small", "approvalPolicy": policy,
            "approvalsReviewer": "user", "sandbox": {"type": sandbox}, "reasoningEffort": "low"})
    };
    let opened = json!({"id": 2, "result": answer("on-request", "workspaceWrite")});
    talk.receive(&opened.to_string());
    talk.take_lines()?;

    assert_eq!(talk.choose(&chosen), Counts::Already);
    for (mode, model, effort, counts) in [
        (Mode::Auto, "large", "low", Counts::WithNextText),
        (Mode::Auto, "small", "high", Counts::WithNextText),
        (Mode::ReadOnly, "small", "low", Counts::AfterNewStart),
        (Mode::ReadOnly, "large", "high", Counts::AfterNewStart),
        (Mode::Auto, "small", "low", Counts::Already),
        (Mode::Auto, "large", "high", Counts::WithNextText),
    ] {
        let chosen = choices(mode, model, effort);
        assert_eq!(talk.choose(&chosen), counts, "{chosen:?}");
    }
    talk.send("one");
    let sent = &talk.take_lines()?[0]["params"];
    assert_eq!(
        (&sent["model"], &sent["effort"]),
        (&json!("large"), &json!("high"))
    );
    Ok(())
}

/// With versions that do not tell it, what was chosen last counts as the mode.
#[test]
fn an_answer_without_settings_tells_nothing() -> TestResult {
    let mut talk = ready()?;
    assert_eq!(talk.uses, []);

    let model = Choices {
        model: Some("small".to_owned()),
        ..Choices::default()
    };
    assert_eq!(talk.choose(&model), Counts::WithNextText);
    let mode = Choices {
        mode: Some(Mode::Auto),
        ..model
    };
    assert_eq!(talk.choose(&mode), Counts::AfterNewStart);

    talk.send("one");
    accept(&mut talk, 3, "turn-1");
    let told = Uses {
        model: Some("small".to_owned()),
        ..Uses::default()
    };
    assert_eq!(talk.uses, [told]);
    Ok(())
}

/// These settings only change what Codex tells, and nothing that it is asked.
#[test]
fn a_changed_mode_is_not_taken_back_by_a_text() -> TestResult {
    let mut talk = ready()?;
    let settings = json!({"model": "small", "effort": Value::Null, "approvalPolicy": "never",
        "approvalsReviewer": "user", "sandboxPolicy": {"type": "dangerFullAccess"}});
    let params = json!({"threadId": "mine", "threadSettings": settings});
    notify(&mut talk, "thread/settings/updated", params);

    talk.send("one");

    let sent = json!({"threadId": "mine", "clientUserMessageId": "1",
        "input": [{"type": "text", "text": "one"}]});
    assert_eq!(talk.take_lines()?[0]["params"], sent);
    assert_eq!(talk.uses, [uses(Mode::FullAccess, "small", None)]);
    Ok(())
}

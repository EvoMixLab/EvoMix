//! Options and decisions for `AskUserQuestion` and `ExitPlanMode`.

use evomix_host::acp::permissions::{
    ALLOW_ONCE, ALLOW_SESSION, MULTI_QUESTION_GUIDANCE, REJECT_AND_STOP, REJECT_WITH_REASON,
    decision_for_option, is_unsupported_ask_user, multi_question_deny_reply,
};
use serde_json::{Value, json};

use crate::permission_context::{allow_rule, context_for, option_ids};
use crate::permission_hook::denied;

fn assert_choices_replace_allow_options(question: &Value) {
    let options = context_for("AskUserQuestion", question.clone(), vec![allow_rule()]).options;
    let ids = option_ids(&options);
    assert_eq!(
        ids,
        ["choice:0", "choice:1", "reject-once", "reject-with-reason"]
    );
    assert!(!ids.contains(&ALLOW_SESSION));
    assert!(!ids.contains(&REJECT_AND_STOP));
    assert_eq!(options[0].name, "React");
    assert_eq!(options[1].name, "Vue");
}

/// Checks that an answer is filed under the full question, because Claude Code ignores the header.
fn assert_choice_answers_question(question: &Value) {
    let context = context_for("AskUserQuestion", question.clone(), vec![]);
    assert_eq!(
        decision_for_option("choice:1", None, &context),
        json!({
            "behavior": "allow",
            "updatedInput": {
                "questions": question["questions"],
                "answers": {"Which framework?": "Vue"}
            }
        })
    );
    assert_eq!(
        decision_for_option("choice:99", None, &context)["behavior"],
        json!("deny")
    );
    assert_eq!(
        decision_for_option(REJECT_WITH_REASON, Some("Use plain text"), &context),
        denied("Use plain text")
    );
}

fn assert_only_one_answer_is_supported(question: &Value) {
    let two_questions = json!({
        "questions": [
            {"question": "Q1?", "header": "One", "options": [{"label": "A"}]},
            {"question": "Q2?", "header": "Two", "options": [{"label": "B"}]}
        ]
    });
    let several_answers = json!({
        "questions": [{"question": "Pick many?", "header": "Many", "options": [{"label": "A"}], "multiSelect": true}]
    });
    let without_multi_select = json!({
        "questions": [{"question": "Pick one?", "header": "One", "options": [{"label": "A"}]}]
    });
    for unsupported in [
        &two_questions,
        &several_answers,
        &json!({"questions": []}),
        &json!({}),
    ] {
        assert!(
            is_unsupported_ask_user("AskUserQuestion", unsupported),
            "{unsupported}"
        );
    }
    assert!(!is_unsupported_ask_user("AskUserQuestion", question));
    assert!(
        !is_unsupported_ask_user("AskUserQuestion", &without_multi_select),
        "missing multiSelect treated leniently as false"
    );
    assert!(
        !is_unsupported_ask_user("Bash", &two_questions),
        "non AskUserQuestion never uses this rule"
    );
}

#[test]
fn ask_user_question_and_exit_plan_mode_options_and_decisions() {
    let question = json!({
        "questions": [{
            "question": "Which framework?",
            "header": "Framework",
            "options": [{"label": "React", "description": "UI lib"}, {"label": "Vue", "description": "Progressive"}],
            "multiSelect": false
        }]
    });
    assert_choices_replace_allow_options(&question);
    assert_choice_answers_question(&question);
    // Claude can fill in these two as well, and would read them as the words of the person.
    let mut answered = question.clone();
    answered["answers"] = json!({"Which framework?": "React", "To production?": "Yes"});
    answered["annotations"] = json!({"Which framework?": {"notes": "And to production"}});
    assert_choice_answers_question(&answered);
    assert_only_one_answer_is_supported(&question);
    assert_eq!(
        multi_question_deny_reply().pointer("/hookSpecificOutput/decision"),
        Some(&denied(MULTI_QUESTION_GUIDANCE))
    );

    let plan = json!({"plan": "## Plan\n1. Do it", "planFilePath": "/tmp/plan.md"});
    let context = context_for("ExitPlanMode", plan.clone(), vec![allow_rule()]);
    assert!(!context.has_option(ALLOW_SESSION));
    assert_eq!(
        decision_for_option(ALLOW_ONCE, None, &context),
        json!({"behavior": "allow", "updatedInput": plan})
    );
}

#[test]
fn multi_question_guidance_message_matches_updated_spec_exactly() {
    assert_eq!(
        MULTI_QUESTION_GUIDANCE,
        "This question needs multiple answers or selections that this dialog cannot collect. Please state your choices in plain text in your next message."
    );
}

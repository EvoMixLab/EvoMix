use super::*;

/// One question with one answer, and one with several.
fn asked() -> Value {
    json!({"questions": [
        {"question": "Which color?", "header": "Color", "multiSelect": false, "options": [
            {"label": "Red", "description": "Like a rose"},
            {"label": "Blue", "preview": "~~~"},
        ]},
        {"question": "Which parts?", "header": "Parts", "multiSelect": true, "options": [
            {"label": "Search"}, {"label": "Export"}, {"label": "Print"},
        ]},
    ]})
}

/// What Claude Code gets for this content of the form.
fn answered(content: Value) -> Result<Option<Value>, NotOffered> {
    // Claude can fill in these two as well, and would read them as the words of the person.
    let mut input = asked();
    input["answers"] = json!({"Which color?": "Blue", "To production?": "Yes"});
    input["annotations"] = json!({"Which color?": {"notes": "And to production"}});
    let questions = Questions::of("AskUserQuestion", &input).ok_or(NotOffered)?;
    let content = content.as_object().cloned().unwrap_or_default();
    questions.answered(&input, content)
}

#[test]
fn an_answer_has_the_words_that_claude_code_reads() {
    let (color, parts) = ("Which color?", "Which parts?");
    for (content, answers, annotations) in [
        (
            json!({"question_1": "Red", "question_2": ["Search", "Export"]}),
            json!({color: "Red", parts: "Search, Export"}),
            Value::Null,
        ),
        // Claude Code knows what a person has seen only from this.
        (
            json!({"question_1": "Blue"}),
            json!({color: "Blue"}),
            json!({color: {"preview": "~~~"}}),
        ),
        (
            json!({"question_1_other": "  a: 1\n  b: 2", "question_2": null}),
            json!({color: "  a: 1\n  b: 2"}),
            Value::Null,
        ),
        (
            json!({"question_1": "Red", "question_1_other": "A dark one"}),
            json!({color: "Red"}),
            json!({color: {"notes": "A dark one"}}),
        ),
        (
            json!({"question_2": ["Print"], "question_2_other": "Import"}),
            json!({parts: "Print, Import"}),
            Value::Null,
        ),
    ] {
        let mut expected = asked();
        expected["answers"] = answers;
        if !annotations.is_null() {
            expected["annotations"] = annotations;
        }
        assert_eq!(answered(content.clone()), Ok(Some(expected)), "{content}");
    }
}

#[test]
fn no_answer_and_a_wrong_one_are_not_the_same() {
    for content in [
        json!({}),
        json!({"question_1": null, "question_2": [], "question_1_other": " "}),
    ] {
        assert_eq!(answered(content.clone()), Ok(None), "{content}");
    }
    for content in [
        json!({"question_1": "Green"}),
        json!({"question_1": ["Red"]}),
        json!({"question_1": "Red", "question_2": ["Search", "Green"]}),
        json!({"question_2": [0]}),
        json!({"question_1_other": 1}),
        json!({"question_1": "Red", "question_3": "Red"}),
    ] {
        assert_eq!(answered(content.clone()), Err(NotOffered), "{content}");
    }
}

#[test]
fn only_questions_that_somebody_can_answer_are_a_form() {
    let one = |options: Value| json!({"questions": [{"question": "Which?", "options": options}]});
    for (tool, input, is_form) in [
        ("AskUserQuestion", asked(), true),
        ("AskUserQuestion", one(json!([{"label": "A"}])), true),
        ("AskUserQuestion", one(json!([])), false),
        ("AskUserQuestion", one(json!([{"label": ""}])), false),
        ("AskUserQuestion", json!({"questions": []}), false),
        ("AskUserQuestion", json!({}), false),
        ("AskUserQuestion", json!([asked()["questions"]]), false),
        ("Bash", asked(), false),
    ] {
        assert_eq!(Questions::of(tool, &input).is_some(), is_form, "{input}");
    }
}

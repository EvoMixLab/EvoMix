use serde_json::Number;

use super::*;
use crate::{Choice, Limits};

#[test]
fn a_line_says_what_was_allowed_or_refused() {
    let grants = vec![
        Grant::SameFiles,
        Grant::SameTool,
        Grant::Rules(vec![owned("Bash(ls)")]),
    ];
    let offer = || Asked {
        grants: grants.clone(),
        only_subagent: true,
        questions: Vec::new(),
    };
    let allowed = |grants| Outcome::Allowed {
        grants,
        only_subagent: true,
    };
    for (places, expected) in [
        (vec![], vec![]),
        (vec![0, 2], vec![grants[0].clone(), grants[2].clone()]),
    ] {
        let answer = Answer::Allow { grants: places };
        assert_eq!(outcome(offer(), answer), allowed(expected));
    }
    let reason = Some(owned("We use pnpm"));
    let refused = Answer::Refuse {
        reason: reason.clone(),
        goes_on: true,
    };
    assert_eq!(outcome(offer(), refused), Outcome::Refused { reason });
}

#[test]
fn an_empty_reason_is_no_reason() {
    // Like an empty own text, an empty reason would show a colon with nothing after it.
    let refused = Answer::Refuse {
        reason: Some(String::new()),
        goes_on: true,
    };
    assert_eq!(
        outcome(offer(Vec::new()), refused),
        Outcome::Refused { reason: None }
    );
}

#[test]
fn a_line_has_each_question_with_its_answer() {
    let option = |label| Choice {
        label: owned(label),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option("One"), option("Two")],
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let input = || Input::YesNo { preset: None };
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let mut asked = Asked {
        questions: names.map(|name| question(name, input())).to_vec(),
        ..Asked::default()
    };
    asked.questions[0].input = choice;
    let number = Number::from_f64(2.5).map(Value::Number);
    // There is no answer for the last question.
    let answers = vec![
        Some(Value::Choice {
            places: vec![0, 1],
            own: Some(owned("mine")),
        }),
        Some(Value::Text(owned("x"))),
        number,
        Some(Value::YesNo(true)),
        Some(Value::Hidden),
        None,
    ];

    let Outcome::Replied(replies) = outcome(asked, Answer::Reply(answers)) else {
        panic!("it is no reply");
    };

    let words = |text| Reply::Words(owned(text));
    let expected = [
        words("One, Two, mine"),
        words("x"),
        words("2.5"),
        Reply::YesNo(true),
        Reply::Hidden,
        Reply::Nothing,
        Reply::Nothing,
    ];
    let expected = names.map(owned).into_iter().zip(expected);
    assert_eq!(replies, expected.collect::<Vec<_>>());
}

#[test]
fn an_answer_without_words_is_nothing() {
    let choice = Input::Choice {
        options: Vec::new(),
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let nothing = Value::Choice {
        places: Vec::new(),
        own: None,
    };
    for value in [nothing, Value::Text(String::new())] {
        assert_eq!(reply(&choice, value), Some(Reply::Nothing));
    }
}

#[test]
fn an_answer_that_does_not_fit_the_request_is_a_misfit() {
    let yes_no = || question("Why?", Input::YesNo { preset: None });
    // A place that the request does not offer would lose the grant beside it without a word.
    let missing_grant = Answer::Allow { grants: vec![0, 7] };
    assert_eq!(outcome(offer(Vec::new()), missing_grant), Outcome::Misfit);
    // A second answer for a question that is not there would be lost without a word.
    let extra = vec![Some(Value::YesNo(true)), Some(Value::YesNo(true))];
    let extra = Answer::Reply(extra);
    assert_eq!(outcome(offer(vec![yes_no()]), extra), Outcome::Misfit);
    // An option that is not there, and a choice for a question that has no options.
    let option = Choice {
        label: owned("One"),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option],
        several: true,
        own_text: false,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let picked = |places: Vec<usize>| vec![Some(Value::Choice { places, own: None })];
    let unknown = Answer::Reply(picked(vec![1]));
    let asked_choice = offer(vec![question("Which?", choice)]);
    assert_eq!(outcome(asked_choice, unknown), Outcome::Misfit);
    let no_options = Answer::Reply(picked(vec![0]));
    assert_eq!(outcome(offer(vec![yes_no()]), no_options), Outcome::Misfit);
}

#[test]
fn a_text_for_a_secret_question_does_not_fit_the_request() {
    // A secret never reaches the database, so a text for one would show what must stay hidden.
    let secret = Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let text = Answer::Reply(vec![Some(Value::Text(owned("hunter2")))]);
    let asked = offer(vec![question("Password?", secret)]);
    assert_eq!(outcome(asked, text), Outcome::Misfit);
}

#[test]
fn a_number_or_own_words_for_a_secret_question_do_not_fit_either() {
    // Only the mark that a secret was given may be stored, so any other answer would show it.
    let secret = || Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let number = Answer::Reply(vec![Some(Value::Number(Number::from(42)))]);
    let own_words = Answer::Reply(vec![Some(Value::Choice {
        places: Vec::new(),
        own: Some(owned("hunter2")),
    })]);
    let asked = offer(vec![question("Password?", secret())]);
    assert_eq!(outcome(asked, number), Outcome::Misfit);
    let asked = offer(vec![question("Password?", secret())]);
    assert_eq!(outcome(asked, own_words), Outcome::Misfit);
}

#[test]
fn an_empty_own_text_adds_no_word() {
    let option = Choice {
        label: owned("One"),
        about: None,
        preview: None,
    };
    let choice = Input::Choice {
        options: vec![option],
        several: true,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let answer = Answer::Reply(vec![Some(Value::Choice {
        places: vec![0],
        own: Some(String::new()),
    })]);
    let asked = offer(vec![question("Which?", choice)]);
    let expected = Outcome::Replied(vec![(owned("Which?"), Reply::Words(owned("One")))]);
    assert_eq!(outcome(asked, answer), expected);
}

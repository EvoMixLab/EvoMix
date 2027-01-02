use serde_json::Number;

use super::{Misfit, What};
use crate::request::{
    About, Action, Answer, Approval, Choice, Grant, Input, Limits, Question, Refusals, Request,
    Value,
};

fn request(about: About, refusals: Refusals) -> Request {
    Request {
        subagent: None,
        call: None,
        reason: None,
        refusals,
        about,
    }
}

fn approval(grants: Vec<Grant>) -> About {
    About::Approval(Approval {
        action: Action::Read("/a".to_owned()),
        details: Vec::new(),
        grants,
        only_subagent: false,
    })
}

fn form(questions: Vec<Question>) -> About {
    About::Questions {
        server: None,
        message: None,
        questions,
    }
}

fn question(input: Input, is_needed: bool) -> Question {
    Question {
        title: None,
        text: "Question".to_owned(),
        is_needed,
        input,
    }
}

fn choices(count: usize) -> Vec<Choice> {
    (0..count)
        .map(|number| Choice {
            label: format!("Option {number}"),
            about: None,
            preview: None,
        })
        .collect()
}

fn misfit(question: Option<usize>, what: What) -> Misfit {
    Misfit { question, what }
}

#[test]
fn an_allowed_grant_must_be_one_the_request_offers() {
    let asks = request(approval(vec![Grant::SameTool]), Refusals::default());
    assert_eq!(asks.misfits(&Answer::Allow { grants: vec![0] }), Vec::new());
    assert_eq!(
        asks.misfits(&Answer::Allow { grants: vec![1] }),
        vec![misfit(None, What::NotOffered)]
    );
}

#[test]
fn a_refusal_must_use_a_way_of_refusing_that_the_request_offers() {
    let refusals = Refusals {
        goes_on: true,
        ..Refusals::default()
    };
    let asks = request(approval(Vec::new()), refusals);
    let refuse = |reason: Option<&str>, goes_on: bool| Answer::Refuse {
        reason: reason.map(str::to_owned),
        goes_on,
    };
    assert_eq!(asks.misfits(&refuse(None, true)), Vec::new());
    assert_eq!(
        asks.misfits(&refuse(None, false)),
        vec![misfit(None, What::NotOffered)]
    );
    assert_eq!(
        asks.misfits(&refuse(Some("Not now"), true)),
        vec![misfit(None, What::NotOffered)]
    );
}

#[test]
fn a_reply_answers_only_questions_and_an_allow_only_an_approval() {
    let asks = request(approval(Vec::new()), Refusals::default());
    assert_eq!(
        asks.misfits(&Answer::Reply(Vec::new())),
        vec![misfit(None, What::NotOffered)]
    );
    let questions = request(
        form(vec![question(Input::YesNo { preset: None }, false)]),
        Refusals::default(),
    );
    assert_eq!(
        questions.misfits(&Answer::Allow { grants: Vec::new() }),
        vec![misfit(None, What::NotOffered)]
    );
}

#[test]
fn a_request_in_the_terminal_takes_no_answer() {
    let terminal = request(About::Terminal, Refusals::default());
    assert_eq!(
        terminal.misfits(&Answer::Allow { grants: Vec::new() }),
        vec![misfit(None, What::NotOffered)]
    );
    assert_eq!(
        terminal.misfits(&Answer::Refuse {
            reason: None,
            goes_on: false
        }),
        vec![misfit(None, What::NotOffered)]
    );
}

#[test]
fn every_needed_question_has_a_value_and_no_more_values_come() {
    let text = Input::Text {
        secret: false,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let asks = request(
        form(vec![
            question(text, true),
            question(Input::YesNo { preset: None }, false),
        ]),
        Refusals::default(),
    );
    assert_eq!(
        asks.misfits(&Answer::Reply(vec![None, None])),
        vec![misfit(Some(0), What::Missing)]
    );
    let extra = vec![
        Some(Value::Text("a".to_owned())),
        None,
        Some(Value::YesNo(true)),
    ];
    assert_eq!(
        asks.misfits(&Answer::Reply(extra)),
        vec![misfit(None, What::NotOffered)]
    );
}

#[test]
fn a_choice_names_options_that_the_question_has() {
    let input = Input::Choice {
        options: choices(2),
        several: false,
        own_text: false,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let pick = |places: Vec<usize>, own: Option<&str>| {
        Answer::Reply(vec![Some(Value::Choice {
            places,
            own: own.map(str::to_owned),
        })])
    };
    assert_eq!(asks.misfits(&pick(vec![1], None)), Vec::new());
    assert_eq!(
        asks.misfits(&pick(vec![2], None)),
        vec![misfit(Some(0), What::NotOffered)]
    );
    assert_eq!(
        asks.misfits(&pick(vec![0, 1], None)),
        vec![misfit(Some(0), What::TooMany)]
    );
    assert_eq!(
        asks.misfits(&pick(Vec::new(), Some("Mine"))),
        vec![misfit(Some(0), What::NotOffered)]
    );
}

#[test]
fn limits_count_chosen_options_and_characters() {
    let input = Input::Choice {
        options: choices(3),
        several: true,
        own_text: false,
        limits: Limits {
            least: Some(2),
            most: Some(2),
        },
        preset: Vec::new(),
    };
    let several = request(form(vec![question(input, true)]), Refusals::default());
    let pick = |places: Vec<usize>| Answer::Reply(vec![Some(Value::Choice { places, own: None })]);
    assert_eq!(
        several.misfits(&pick(vec![0])),
        vec![misfit(Some(0), What::TooFew)]
    );
    assert_eq!(
        several.misfits(&pick(vec![0, 1, 2])),
        vec![misfit(Some(0), What::TooMany)]
    );

    let text = Input::Text {
        secret: false,
        form: None,
        limits: Limits {
            least: Some(3),
            most: Some(5),
        },
        preset: None,
    };
    let words = request(form(vec![question(text, false)]), Refusals::default());
    let say = |words: &str| Answer::Reply(vec![Some(Value::Text(words.to_owned()))]);
    // Three characters of nine bytes: the limit counts characters.
    assert_eq!(words.misfits(&say("\u{65e5}\u{672c}\u{8a9e}")), Vec::new());
    assert_eq!(
        words.misfits(&say("ab")),
        vec![misfit(Some(0), What::TooShort)]
    );
    assert_eq!(
        words.misfits(&say("abcdef")),
        vec![misfit(Some(0), What::TooLong)]
    );
}

#[test]
fn a_number_is_a_number_whole_and_within_its_limits() -> Result<(), serde_json::Error> {
    let input = Input::Number {
        whole: true,
        least: Some(Number::from(1)),
        most: Some(Number::from(10)),
        preset: None,
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let give = |value: Value| Answer::Reply(vec![Some(value)]);
    assert_eq!(
        asks.misfits(&give(Value::Number(Number::from(5)))),
        Vec::new()
    );
    assert_eq!(
        asks.misfits(&give(Value::Text("5".to_owned()))),
        vec![misfit(Some(0), What::NotANumber)]
    );
    assert_eq!(
        asks.misfits(&give(Value::Number(serde_json::from_str("1.5")?))),
        vec![misfit(Some(0), What::NotWhole)]
    );
    assert_eq!(
        asks.misfits(&give(Value::Number(Number::from(0)))),
        vec![misfit(Some(0), What::TooSmall)]
    );
    assert_eq!(
        asks.misfits(&give(Value::Number(Number::from(11)))),
        vec![misfit(Some(0), What::TooBig)]
    );
    Ok(())
}

#[test]
fn a_written_own_answer_is_a_chosen_option() {
    let input = Input::Choice {
        options: choices(2),
        several: true,
        own_text: true,
        limits: Limits {
            least: Some(1),
            most: None,
        },
        preset: Vec::new(),
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let own_only = Answer::Reply(vec![Some(Value::Choice {
        places: Vec::new(),
        own: Some("Mine".to_owned()),
    })]);
    assert_eq!(asks.misfits(&own_only), Vec::new());
}

#[test]
fn a_chosen_option_counts_once_however_often_it_is_named() {
    let input = Input::Choice {
        options: choices(3),
        several: true,
        own_text: false,
        limits: Limits {
            least: Some(2),
            most: None,
        },
        preset: Vec::new(),
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let twice = Answer::Reply(vec![Some(Value::Choice {
        places: vec![0, 0],
        own: None,
    })]);
    assert_eq!(asks.misfits(&twice), vec![misfit(Some(0), What::TooFew)]);
}

#[test]
fn a_written_own_answer_is_one_choice_when_only_one_may_be_chosen() {
    let input = Input::Choice {
        options: choices(2),
        several: false,
        own_text: true,
        limits: Limits::default(),
        preset: Vec::new(),
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let both = Answer::Reply(vec![Some(Value::Choice {
        places: vec![0],
        own: Some("Mine".to_owned()),
    })]);
    assert_eq!(asks.misfits(&both), vec![misfit(Some(0), What::TooMany)]);
}

#[test]
fn a_whole_number_beyond_64_bits_is_not_whole() -> Result<(), serde_json::Error> {
    let input = Input::Number {
        whole: true,
        least: None,
        most: None,
        preset: None,
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let give = |value: Value| Answer::Reply(vec![Some(value)]);
    let beyond: Number = serde_json::from_str("-9223372036854775809")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(beyond))),
        vec![misfit(Some(0), What::NotWhole)]
    );
    let float: Number = serde_json::from_str("2.0")?;
    assert_eq!(asks.misfits(&give(Value::Number(float))), Vec::new());
    Ok(())
}

#[test]
fn a_number_beyond_64_bits_does_not_fit_even_when_it_need_not_be_whole()
-> Result<(), serde_json::Error> {
    let input = Input::Number {
        whole: false,
        least: None,
        most: None,
        preset: None,
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let give = |value: Value| Answer::Reply(vec![Some(value)]);
    let beyond: Number = serde_json::from_str("18446744073709551617")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(beyond))),
        vec![misfit(Some(0), What::TooBig)]
    );
    let below: Number = serde_json::from_str("-9223372036854775809")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(below))),
        vec![misfit(Some(0), What::TooSmall)]
    );
    let largest: Number = serde_json::from_str("18446744073709551615")?;
    assert_eq!(asks.misfits(&give(Value::Number(largest))), Vec::new());
    Ok(())
}

#[test]
fn a_float_from_2_pow_53_on_does_not_fit_even_when_it_need_not_be_whole()
-> Result<(), serde_json::Error> {
    let input = Input::Number {
        whole: false,
        least: None,
        most: None,
        preset: None,
    };
    let asks = request(form(vec![question(input, true)]), Refusals::default());
    let give = |value: Value| Answer::Reply(vec![Some(value)]);
    let float: Number = serde_json::from_str("9007199254740993.0")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(float))),
        vec![misfit(Some(0), What::TooBig)]
    );
    let below: Number = serde_json::from_str("-9007199254740993.0")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(below))),
        vec![misfit(Some(0), What::TooSmall)]
    );
    let exact: Number = serde_json::from_str("9007199254740991.0")?;
    assert_eq!(asks.misfits(&give(Value::Number(exact))), Vec::new());
    let integer_literal: Number = serde_json::from_str("9007199254740993")?;
    assert_eq!(
        asks.misfits(&give(Value::Number(integer_literal))),
        Vec::new()
    );
    Ok(())
}

#[test]
fn a_secret_comes_as_text_and_is_never_offered_as_hidden() {
    let input = Input::Text {
        secret: true,
        form: None,
        limits: Limits::default(),
        preset: None,
    };
    let asks = request(form(vec![question(input, false)]), Refusals::default());
    assert_eq!(
        asks.misfits(&Answer::Reply(vec![Some(Value::Text("pw".to_owned()))])),
        Vec::new()
    );
    assert_eq!(
        asks.misfits(&Answer::Reply(vec![Some(Value::Hidden)])),
        vec![misfit(Some(0), What::NotOffered)]
    );
}

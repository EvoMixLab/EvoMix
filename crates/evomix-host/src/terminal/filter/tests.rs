use super::*;
use crate::terminal::{BlockedBy, ReportedState};

const REPORTS: &str =
    "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

#[test]
fn the_name_of_the_terminal_is_answered_in_both_forms() {
    let name = concat!("\x1bP>|EvoMix ", env!("CARGO_PKG_VERSION"), "\x1b\\");
    for query in [b"\x1b[>0q".as_slice(), b"\x1b[>q".as_slice()] {
        assert!(Filter::new().read(query).answers == name.as_bytes());
    }
}

#[test]
fn the_question_about_reports_is_answered_in_both_forms() {
    for query in [
        b"\x1b]7501;?\x07".as_slice(),
        b"\x1b]7501;?\x1b\\".as_slice(),
    ] {
        assert!(Filter::new().read(query).answers == REPORTS.as_bytes());
    }
}

#[test]
fn the_question_about_reports_gets_no_answer_after_idle() {
    let mut filter = Filter::new();
    let passed = filter.read(b"\x1b]7501;state=idle:app=claude-code\x07");
    assert_eq!(passed.reports, [ReportedState::Idle]);
    assert!(filter.read(b"\x1b]7501;?\x07").answers.is_empty());
}

#[test]
fn reports_are_read_until_the_end() {
    let cases: [(&str, Option<ReportedState>); 9] = [
        (
            "\x1b]7501;state=idle:app=claude-code\x07",
            Some(ReportedState::Idle),
        ),
        (
            "\x1b]7501;app=claude-code:state=working\x07",
            Some(ReportedState::Working),
        ),
        (
            "\x1b]7501;state=blocked:kind=permission\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::Permission))),
        ),
        (
            "\x1b]7501;state=blocked:kind=question\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::Question))),
        ),
        (
            "\x1b]7501;state=blocked:kind=auth\x07",
            Some(ReportedState::Blocked(Some(BlockedBy::SignIn))),
        ),
        (
            "\x1b]7501;state=blocked:kind=new\x07",
            Some(ReportedState::Blocked(None)),
        ),
        ("\x1b]7501;state=done\x07", Some(ReportedState::Done)),
        ("\x1b]7501;state=error\x07", Some(ReportedState::Error)),
        ("\x1b]7501;state=new\x07", None),
    ];
    for (index, (input, expected)) in cases.into_iter().enumerate() {
        let reports = Filter::new().read(input.as_bytes()).reports;
        assert!(
            reports == expected.into_iter().collect::<Vec<_>>(),
            "case {index}"
        );
    }
}

#[test]
fn a_marked_screen_that_ends_is_seen_once() {
    let mut filter = Filter::new();
    assert!(!filter.read(b"\x1b[?2026habc").finished_one);
    assert!(filter.read(b"\x1b[?2026l").finished_one);
    assert!(!filter.read(b"x").finished_one);
}

#[test]
fn may_pass_knows_only_the_answers_to_the_questions() {
    let answers = [
        "\x1b[?6c",
        "\x1b[>0;2600;1c",
        "\x1b[0n",
        "\x1b[1;1R",
        "\x1b[8;50;200t",
        "\x1b[?2026;2$y",
        "\x1b[?1016;0$y",
    ];
    for answer in answers {
        assert!(may_pass(answer));
        for at in 0..=answer.len() {
            let mut changed = answer.to_owned();
            changed.insert(at, 'x');
            assert!(!may_pass(&changed), "an answer with a letter at {at}");
        }
    }
    for answer in ["\x1b[?0u", "\x1b]52;c;aGk=\x07", "\x1b[4;72;160t"] {
        assert!(!may_pass(answer), "a sequence that is not an answer");
    }
}

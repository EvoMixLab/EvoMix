//! The answers of the emulator, the sequences it keeps, and the limits that hold against any
//! output.

use fastrand::Rng;

use super::{NAME, REPORTS, read, rows};
use crate::terminal::{ReportedState, Screen, made_up};

#[test]
fn a_crash_of_the_emulator_is_reported() {
    let output = b"\x1b[>1u".repeat(5000);
    assert!(Screen::new(200, 50, 0).read(&output).is_ok());
    let mut screen = Screen::with_kitty_keyboard(200, 50, 1000);
    read(&mut screen, &b"x\r\n".repeat(60));
    assert!(screen.read(&output).is_err());
    // Nobody reads what a crashed emulator has kept.
    assert!(screen.read(b"y").is_err() && screen.resize(100, 40).is_err());
    assert!(screen.line(0).runs.is_empty() && screen.letter(0, 0).is_none());
    assert!(screen.take_changed_rows().is_empty() && screen.above().is_empty());
}

#[test]
fn random_output_does_not_crash_it() {
    let mut rng = Rng::with_seed(7);
    let outputs = [
        made_up::random_bytes(&mut rng, 4 << 20),
        made_up::escape_codes(&mut rng, 4 << 20),
    ];
    for output in outputs {
        let mut screen = Screen::new(200, 50, 1000);
        let mut lines = 50u16;
        let mut rest = output.as_slice();
        while !rest.is_empty() {
            let (piece, later) = rest.split_at((1 + rng.usize(..4096)).min(rest.len()));
            assert!(screen.read(piece).is_ok());
            rest = later;
            if rng.u8(..8) == 0 {
                let columns = 20 + rng.u16(..180);
                lines = 5 + rng.u16(..45);
                assert!(screen.resize(columns, lines).is_ok());
            }
        }
        for row in 0..i32::from(lines) {
            let _ = screen.line(row);
        }
        let history = screen.above().end - screen.above().start;
        for back in 1..=history as i32 {
            let _ = screen.line(-back);
        }
    }
}

#[test]
fn the_questions_get_exactly_these_answers() {
    let cases = [
        ("\x1b[>0q", NAME),
        ("\x1b[>q", NAME),
        ("\x1b]7501;?\x07", REPORTS),
        ("\x1b]7501;?\x1b\\", REPORTS),
        ("\x1b[c", "\x1b[?6c"),
        ("\x1b[>c", "\x1b[>0;2600;1c"),
        ("\x1b[5n", "\x1b[0n"),
        ("\x1b[6n", "\x1b[1;1R"),
        ("\x1b[18t", "\x1b[8;50;200t"),
        ("\x1b[?2026$p", "\x1b[?2026;2$y"),
        ("\x1b[?1016$p", "\x1b[?1016;0$y"),
        ("\x1b[4$p", "\x1b[4;2$y"),
    ];
    for (index, (question, answer)) in cases.into_iter().enumerate() {
        let mut screen = Screen::new(200, 50, 0);
        let said = read(&mut screen, question.as_bytes());
        assert!(said.answers == answer.as_bytes(), "question {index}");
    }
}

#[test]
fn the_colors_of_the_theme_are_answered_in_light_and_dark() {
    let mut screen = Screen::new(200, 50, 0);
    let light = read(&mut screen, b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]12;?\x07").answers;
    let expected: &[u8] = b"\x1b]10;rgb:0000/0000/0000\x07\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b]12;rgb:0000/0000/0000\x07";
    assert!(light == expected, "light theme");
    screen.set_dark(true);
    let dark = read(&mut screen, b"\x1b]10;?\x07\x1b]11;?\x1b\\").answers;
    let expected: &[u8] = b"\x1b]10;rgb:ffff/ffff/ffff\x07\x1b]11;rgb:0000/0000/0000\x1b\\";
    assert!(dark == expected, "dark theme");
}

#[test]
fn nothing_else_is_answered_and_nothing_else_happens() {
    let cases = [
        "\x1b[?u",
        "\x1b[>1u",
        "\x1b[=c",
        "\x1b[14t",
        "\x1b[16t",
        "\x1b[21t",
        "\x1b[8;10;10t",
        "\x1b]52;c;aGk=\x07",
        "\x1b]52;c;?\x07",
        "\x1b]4;1;?\x07",
        "\x1b]4;1;#ffffff\x07",
        "\x1b]10;#ffffff\x07",
        "\x1b]104\x07",
        "\x1b]9;hi\x07",
        "\x1b]777;notify;a;b\x07",
        "\x1b]1337;File=:AAAA\x07",
        "\x1bP$qm\x1b\\",
        "\x1bP+q544e\x1b\\",
        "\x1bPq#0;2;0;0;0#0~~\x1b\\",
        "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
        "\x07",
    ];
    for (index, case) in cases.into_iter().enumerate() {
        let mut screen = Screen::new(200, 50, 0);
        let said = screen.read(case.as_bytes());
        assert!(
            said.is_ok_and(|said| said.answers.is_empty()),
            "case {index}"
        );
        assert!(rows(&screen).is_empty(), "case {index}");
        assert_eq!((screen.columns(), screen.rows()), (200, 50), "case {index}");
        let theme = read(&mut screen, b"\x1b]11;?\x07").answers;
        assert!(theme == b"\x1b]11;rgb:ffff/ffff/ffff\x07", "case {index}");
    }
    // Here the emulator has an answer, but not one of those that may pass.
    let mut screen = Screen::with_kitty_keyboard(200, 50, 0);
    assert!(read(&mut screen, b"\x1b[?u").answers.is_empty());
}

#[test]
fn a_report_and_the_question_whether_they_are_understood_are_handed_on() {
    let mut screen = Screen::new(200, 50, 0);
    let asked = read(&mut screen, b"\x1b]7501;?\x07");
    assert!(asked.was_asked && asked.reports.is_empty());
    let idle = read(&mut screen, b"\x1b]7501;state=idle:app=claude-code\x07");
    assert!(!idle.was_asked && idle.reports == [ReportedState::Idle]);
}

#[test]
fn the_six_questions_of_claude_code_are_answered_in_order() {
    let question = b"\x1b[>0q\x1b[?u\x1b]7501;?\x07\x1b[c\x1b[?2026$p\x1b[?1016$p";
    let expected = [
        NAME,
        REPORTS,
        "\x1b[?6c",
        "\x1b[?2026;2$y",
        "\x1b[?1016;0$y",
    ]
    .concat();
    for cut in 0..=question.len() {
        let mut screen = Screen::new(200, 50, 1000);
        let (first, second) = question.split_at(cut);
        let mut answers = read(&mut screen, first).answers;
        answers.extend(read(&mut screen, second).answers);
        assert!(answers == expected.as_bytes(), "cut at {cut}");
    }
}

#[test]
fn a_title_is_known_but_a_huge_one_is_not() {
    let mut screen = Screen::new(20, 4, 0);
    read(&mut screen, b"\x1b]0;one\x07");
    assert!(screen.title() == "one");
    let huge = format!("\x1b]0;{}\x07", "t".repeat(1025));
    read(&mut screen, huge.as_bytes());
    assert!(screen.title() == "one");
}

#[test]
fn a_link_that_is_too_long_ends_the_one_before_it() {
    let mut screen = Screen::new(20, 4, 0);
    let long = "a".repeat(2049);
    let output = format!("\x1b]8;;https://a.example\x07a\x1b]8;;{long}\x07b");
    read(&mut screen, output.as_bytes());
    let runs = screen.line(0).runs;
    assert_eq!(runs.len(), 2);
    assert!(runs[0].link.as_deref() == Some("https://a.example"));
    assert!(runs[1].text == "b" && runs[1].link.is_none());
}

#[test]
fn a_sequence_without_an_end_is_not_kept() {
    let sequences = [
        ("\x1b]0;", "\x07"),
        ("\x1bP", "\x1b\\"),
        ("\x1b_", "\x1b\\"),
    ];
    for (opening, end) in sequences {
        let mut screen = Screen::new(20, 4, 0);
        read(&mut screen, opening.as_bytes());
        let piece = vec![b'x'; 4096];
        for _ in 0..(1 << 20) / 4096 {
            assert!(screen.read(&piece).is_ok());
        }
        read(&mut screen, format!("{end}ok").as_bytes());
        assert!(rows(&screen) == ["ok"], "after {opening:?}");
    }
}

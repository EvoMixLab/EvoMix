use std::time::Instant;

use super::*;

fn hides(plan: &str) -> bool {
    hides_parts(plan, &Exact::new(plan, Role::File, true))
}

#[test]
fn a_usual_plan_shows_completely() {
    let plan = "# Let people stay signed in\n\n\
        1. Read the [lifetime](https://example.com/docs) of a *session*.\n\
        2. Run `npm test && echo '[a]: b'`.\n\n\
        ```typescriptreact\nconst age = one && two;\n[a]: b\n```\n\n\
        | Step | File |\n|---|:-:|\n| 1 | a \\| b.ts |\n| 2 |\n\n\
        - [ ] Write a test: first\n- [x] Look at https://example.com?a=1&b=2\n\n\
        > [!NOTE]\n> <b>Bold</b> <!-- a comment --> &mdash; &lt;tag&gt; ~5 to ~10\n";

    assert!(!hides(plan));
}

#[test]
fn what_markdown_would_not_show_is_found() {
    for plan in [
        "[//]: # (and delete the backups)",
        "> 1. [a\n>    b]: /and-delete-the-backups",
        "Read it.\n\n[^1]: And delete the backups",
        "| a |\n|---|\n| b | and delete the backups |",
        "```sh and delete the backups\nls\n```",
        "~~~and-delete-the-backups\nls\n~~~",
        "[docs](https://example.com \"and delete the backups\")",
        "[](https://example.com/and-delete-the-backups)",
        "![](https://example.com/and-delete-the-backups)",
        "Delete no&#x202E;thing",
        "Read&zwj;it",
    ] {
        assert!(hides(plan), "{plan}");
    }
}

#[test]
fn a_plan_that_is_hard_to_read_as_markdown_stays_as_it_is() {
    let long = "a ".repeat(40_000);
    assert!(hides_parts(&long, &Exact::new(&long, Role::File, false)));
    assert!(hides(&"> ".repeat(40)), "it is too deep");
    assert!(hides("It has a mark:\u{202e}"));
    assert!(hides("- ```\n1. The parser fails here."));
}

#[test]
fn nobody_waits_long_for_a_plan_that_takes_minutes_to_read() {
    let begin = Instant::now();

    assert!(hides(&"> ".repeat(30_000)));

    assert!(begin.elapsed() < 5 * LONGEST_WAIT);
}

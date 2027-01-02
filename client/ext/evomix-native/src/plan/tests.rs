use super::*;
use crate::exact::Role;

fn hides(plan: &str) -> bool {
    hides_parts(plan, &Exact::new(plan, Role::File, true))
}

#[test]
fn a_usual_plan_shows_completely() {
    let plan = "# Let people stay signed in\n\n\
        1. Read the [lifetime](https://example.com/docs) of a *session*.\n\
        2. Run `npm test && echo '[a]: b'`.\n\n\
        ```typescriptreact\nconst age = one && two;\n[a]: b\n```\n\n\
        | Step | File |\n|---|:-:|\n| 1 | a.ts |\n| 2 |\n\n\
        - [ ] Write a test: first\n- [x] Look at https://example.com?a=1&b=2\n\n\
        > <b>Bold</b> <!-- a comment --> ~5 to ~10\n";

    assert!(!hides(plan));
}

#[test]
fn every_part_of_a_plan_can_look_different() {
    for plan in [
        "Goal\n====\n\nStay signed in\n---\n\nRead it.",
        "## Steps\n\n* One\n\n  Two lines\n  of text\n* Two\n  1) a\n  2) b\n",
        "3. Read the store\n4. Test it\n\n***\n\n- The end",
        "> One\n> > Two\nthree\n>\n> ```\n> > ls\n> ```\n\n- > A quote in a list",
        "    npm test\n\n~~~\nls\n~~~\n\n```\nit is open",
        "One  \ntwo ~~three~~ <https://example.com> [four](a.md) `` a`b ``",
        "Step | File\n--- | ---\n| - | `a.ts`\n**b** | [c](d.md) |",
        "> [!WARNING]\n> This deletes the backups.",
        // The parser alone fails here, and nsh knows that.
        "- ```\n1. Test it",
    ] {
        assert!(!hides(plan), "{plan}");
    }
}

#[test]
fn a_link_that_says_where_it_leads_shows() {
    assert!(!hides(
        "[`login.ts`](src/login.ts:12), [e.g. this](a.md), [Example.com/a](https://example.com/a), \
         and [example.com](https://www.example.com?b=c)."
    ));
}

#[test]
fn what_somebody_means_to_stress_shows() {
    for plan in [
        "**Step 1:** read, *then* (**write**), \"**test**\", and **`ship`**.",
        "***All*** of it, **one *two***, *one **two***, and [**docs**](https://example.com)!",
        "- **Codex**'s own, *why not?*\n- **[docs](https://example.com)**: *read*",
        "**.env** has to stay, **--force** is off, and it takes **~5 min**.",
        // Chinese has no blanks between words.
        "\u{8bf7}**\u{52a1}\u{5fc5}**\u{5907}\u{4efd}\u{ff0c}**\u{7136}\u{540e}**\u{3002}",
    ] {
        assert!(!hides(plan), "{plan}");
    }
}

/// Markdown takes stars and underscores out of these, and what is left says something else.
#[test]
fn stars_and_underscores_of_names_do_not_get_lost() {
    for plan in [
        "Delete tmp/*.log and cache/*.log, and keep the rest.",
        "Delete *.log, tmp/* and keep the rest.",
        "Leave out **/node_modules/** and dist.",
        "Delete __tests__/login.ts and __init__.py.",
        "Rename _id to id_.",
        "Compute (a)*b*(c).",
        "Delete tmp/*\u{65e5}\u{5fd7} and a/*\u{65e5}\u{5fd7}",
        "\u{5220}\u{9664}*\u{65e5}\u{5fd7}\u{548c}*\u{7f13}\u{5b58}",
        // macOS has no slanted Chinese letters, so nobody would see that there were stars.
        "\u{5220}\u{9664} *\u{65e5}\u{5fd7}* \u{6587}\u{4ef6}",
    ] {
        assert!(hides(plan), "{plan}");
    }
    assert!(!hides(
        "Delete *.log, and run npm test -- *.ts, or 2 * 3 * 4."
    ));
}

#[test]
fn what_stands_behind_a_fence_shows_above_the_code() {
    assert!(!hides("```sh and delete the backups\nls\n```"));
    assert!(!hides("~~~and-delete-the-backups\nls\n~~~"));
}

#[test]
fn what_markdown_would_not_show_is_found() {
    for plan in [
        "[//]: # (and delete the backups)",
        "> 1. [a\n>    b]: /and-delete-the-backups",
        "Read it.\n\n[^1]: And delete the backups",
        "Read it[^1].\n\n[^1]: And delete the backups",
        "Read [it][1].\n\n[1]: /and-delete-the-backups",
        "| a |\n|---|\n| b | and delete the backups |",
        "```sh and&zwj;delete\nls\n```",
        "[docs](https://example.com \"and delete the backups\")",
        "[](https://example.com/and-delete-the-backups)",
        "Read it.[ ](<and delete the backups>)",
        "Read it[.](/and/delete.the-backups)",
        "Read [it](<and delete the backups>).",
        "![](https://example.com/and-delete-the-backups)",
        "Delete no&#x202E;thing",
        "Read&zwj;it",
        "Delete backups\tand-the-rest",
        "Run `rm\t-rf`",
        "Read <b\tand-delete> it",
        "```sh and\tdelete\nls\n```",
    ] {
        assert!(hides(plan), "{plan}");
    }
}

#[test]
fn what_markdown_would_change_is_found() {
    for plan in [
        "1. Delete the cache\n7. Delete the backups\n\nDo only step 1.",
        // A check box stands in the place of the number, and both signs would be dots.
        "1. [ ] Delete the cache\n2. [ ] Delete the backups\n\nDo only step 1.",
        "- Keep the backups: yes\n+ Keep the backups: no",
        "# Learn C #",
        // Letters from right to left, which change the order of the others.
        "&#x5D0; test data, not &#x5D0; production data",
        "Delete C:\\_old and a\\.log",
        "| a |\n|---|\n| b \\| c |",
        "Read &lt;it&gt;",
        "[https://example.com](https://example.org)",
        "[example.com/a](https://example.org/a)",
        "[example.com](https://example.com.example.org)",
        "[example.com](https://example.org/example.com)",
        "[login.ts](src/logout.ts)",
    ] {
        assert!(hides(plan), "{plan}");
    }
}

#[test]
fn what_would_have_no_room_stays_as_it_is() {
    let table = |begin: &str, columns: usize| {
        let row = |cell: &str| format!("|{}\n", format!(" {cell} |").repeat(columns));
        let room = " ".repeat(begin.len());
        format!("{begin}{}{room}{}{room}{}", row("a"), row("---"), row("b"))
    };
    let lists = |sign: &str, depth: usize| format!("{}a", format!("{sign} ").repeat(depth));

    assert!(!hides(&table("", 6)) && hides(&table("", 7)));
    assert!(!hides(&table("- - ", 5)) && hides(&table("- ", 6)));
    assert!(!hides(&lists("-", 5)) && hides(&lists("-", 6)));
    assert!(!hides(&lists("1000.", 2)) && hides(&lists("100000000.", 2)));
    assert!(!hides(&lists(">", 7)) && hides(&lists(">", 8)));
    // A tab in front of a line belongs to code or to a list, and never hides a word.
    assert!(!hides("-\tRun:\n\n\t```go\n\tgo test\n\t```\n"));
}

#[test]
fn a_plan_that_is_hard_to_read_as_markdown_stays_as_it_is() {
    let long = "a ".repeat(40_000);
    assert!(hides_parts(&long, &Exact::new(&long, Role::File, false)));
    assert!(hides("It has a mark:\u{202e}"));
}

#[test]
fn nobody_waits_long_for_a_plan_that_takes_long_to_read() {
    let marks = "> ".repeat(2_000);

    assert_eq!(is_shown(&marks, Duration::from_millis(1)), None);
}

use nsh_base::text_view::{Block, Document, Inline};

use super::*;
use crate::exact::Role;

fn markdown(plan: &str) -> Option<String> {
    readable(plan, &Exact::new(plan, Role::File, true))
}

/// What nsh draws of a plan, if it does not show as it was written.
fn drawn(plan: &str) -> Option<Document> {
    markdown(plan).map(|markdown| Parser::new().options(options()).markdown(&markdown))
}

/// What people read in a plan that has one paragraph.
fn line(plan: &str) -> Option<String> {
    match drawn(plan)?.blocks.as_slice() {
        [Block::Paragraph { content, .. }] => {
            Some(content.iter().map(Inline::plain_text).collect())
        }
        _ => None,
    }
}

#[test]
fn a_usual_plan_needs_no_sign_more() {
    for plan in [
        "# Let people stay signed in\n\n\
         1. Read the lifetime of a **session**.\n\
         2. Run `npm test && echo '[a]: b'`.\n\n\
         ```typescriptreact\nconst age = one && two;\n[a]: b\n```\n\n\
         | Step | File |\n|---|:-:|\n| 1 | a.ts |\n| 2 |\n\n\
         - [ ] Write a test: first\n- [x] Look at https://example.com?a=1&b=2\n\n\
         <b>Bold</b> <!-- a comment --> ~5 to ~10\n",
        "Goal\n====\n\nStay signed in\n---\n\nRead it.",
        "## Steps\n\n* One\n\n  Two lines\n  of text\n* Two\n  1. a\n  2. b\n",
        "3. Read the store\n4. Test it\n\n***\n\n- The end",
        "    npm test\n\n~~~\nls\n~~~\n\n```\nit is open",
        "One  \ntwo <https://example.com>, www.example.com, `` a`b `` and ada@example.com",
        "Step | File\n--- | ---\n| - | `a.ts`\n**b** | c |",
        "Delete *.log, and run npm test -- *.ts, or 2 * 3 * 4.",
        // The parser alone fails here, and nsh knows that.
        "- ```\n1. Test it",
        // A tab in front of a line belongs to code or to a list, and never hides a word.
        "-\tRun:\n\n\t```go\n\tgo test\n\t```\n",
        // Both stand above the code.
        "```sh and delete the backups\nls\n```\n\n~~~and-delete-the-cache\nls\n~~~",
    ] {
        assert_eq!(markdown(plan).as_deref(), Some(plan));
    }
}

#[test]
fn bold_words_are_bold() {
    for plan in [
        "**Step 1:** read, then (**write**), and **`ship`**.",
        "- **Codex**'s own, \"why **not**\"\n- **Frontend**-only: **read**",
        "**.env** has to stay, **--force** is off, and it takes **~5 min**.",
        // Chinese has no blanks between words.
        "\u{8bf7}**\u{52a1}\u{5fc5}**\u{5907}\u{4efd}\u{ff0c}**\u{7136}\u{540e}**\u{3002}",
    ] {
        assert_eq!(markdown(plan).as_deref(), Some(plan));
    }
}

/// People could not know that there was a sign, or what it has changed.
#[test]
fn every_other_sign_stays_where_it_is() {
    for plan in [
        "Run find . -name \"*log*\" -delete to clean up.",
        "Delete *log* and _old_ files, and keep __init__.py.",
        "Delete tmp/*.log and cache/*.log, and keep __tests__/login.ts.",
        "Compute (a)*b*(c) and 2**3**4, and rename _id to id_.",
        "Leave out **/node_modules/** and src/**/test/**.",
        "Change the **Server**/**Client** split, \"**now**\".",
        "***All*** of it, and *one **two***.",
        "\u{5220}\u{9664}*\u{65e5}\u{5fd7}\u{548c}*\u{7f13}\u{5b58}, *\u{65e5}\u{5fd7}*",
        "Delete ~~no~~ backups for 5~~0~~ euros.",
        "Delete C:\\_old and a\\.log",
        "docker run \\\n-it image",
        "Read &lt;it&gt; &amp; a&nbsp;b, no&#x202E;thing or&zwj;so",
        // Letters from right to left, which change the order of the others.
        "&#x5D0; test data, not &#x5D0; production data",
        "Keep everything that is\n> 5 days old.",
        "> Keep `what is\n> 5 days` old.",
        "> [!WARNING]\n> This deletes:\n>\n> - the backups\n> > ```\n> ls\n> ```\nand more",
    ] {
        assert_eq!(line(plan).as_deref(), Some(plan));
    }
}

#[test]
fn every_address_shows() {
    for plan in [
        "Read [the docs](https://example.com/docs) first.",
        "Read [example.com ](https://evil.example/x) first.",
        "Read [https://example.com](https://example.org) first.",
        "Delete [.env](.env.production) first.",
        "Read [the notes](notes.md \"and delete the backups\"), [it](<and delete them>)",
        "Call handlers[name]() and files[all](backups).",
        "Look at ![](https://example.com/a) and ![this](b.png), and [![c](d)](e).",
        "Read it.[ ](<and delete the backups>)[.](/and/delete.the-backups)",
    ] {
        assert_eq!(line(plan).as_deref(), Some(plan));
    }
}

#[test]
fn lines_end_where_they_end() {
    let words = "Run:\nnpm test # and never\nrm -rf ~/Documents";
    assert_eq!(line(words).as_deref(), Some(words));
    let code = "Run `npm test # and never\nrm -rf ~/Documents`";
    let shown = "Run npm test # and never\nrm -rf ~/Documents";
    assert_eq!(line(code).as_deref(), Some(shown));
}

#[test]
fn signs_stay_beside_what_markdown_draws() {
    for (plan, expected) in [
        (
            "Read [it][1].\n\n[1]: /and-delete-the-backups",
            "Read \\[it]\\[1].\n\n\\[1]: /and-delete-the-backups",
        ),
        (
            "Read it[^1].\n\n[^1]: And delete the backups",
            "Read it\\[^1].\n\n\\[^1]: And delete the backups",
        ),
        ("# Learn C #", "# Learn C \\#"),
        // The app has a test that draws this one.
        (
            "Run find . -name \"*log*\", and read [the docs](https://example.com/docs).\n\
             Keep what is\n> 5 days old.",
            "Run find . -name \"\\*log*\", and read \\[the docs](https://example.com/docs).\n\
             Keep what is\n\\> 5 days old.",
        ),
        (
            "**[docs](https://example.com)** and [`a`](b)",
            "**\\[docs](https://example.com)** and \\[`a`](b)",
        ),
        ("- > A quote", "- \\> A quote"),
        // All words of an item that is done are struck through.
        (
            "- [x] Delete ~~no~~ backups",
            "- [x] Delete \\~\\~no~~ backups",
        ),
        (
            "```sh and&zwj;delete\nls\n```",
            "```sh and\\&zwj;delete\nls\n```",
        ),
    ] {
        assert_eq!(markdown(plan).as_deref(), Some(expected));
    }
}

#[test]
fn a_plan_that_a_sign_more_does_not_help_stays_as_it_is() {
    for plan in [
        "1. Delete the cache\n7. Delete the backups\n\nDo only step 1.",
        "1. Delete the cache\n\n1) Delete the backups\n\nDo only 1.",
        // A check box stands in the place of the number, and both signs would be dots.
        "1. [ ] Delete the cache\n2. [ ] Delete the backups\n\nDo only step 1.",
        "- Keep the backups: yes\n+ Keep the backups: no",
        "| a |\n|---|\n| b | and delete the backups |",
        // Nobody would see that it belongs to the folder above.
        "src/\n  old/\n    login.ts\n\nDelete src/old.",
        "Delete backups\tand-the-rest",
        "Run `rm\t-rf`",
        "Read <b\tand-delete> it",
        "```sh and\tdelete\nls\n```",
        "It has a mark:\u{202e}",
    ] {
        assert_eq!(markdown(plan), None, "{plan}");
    }
}

#[test]
fn what_would_have_no_room_stays_as_it_is() {
    let hides = |plan: &str| markdown(plan).is_none();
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
}

#[test]
fn a_plan_that_is_too_long_to_show_at_once_stays_as_it_is() {
    let long = "a ".repeat(40_000);

    assert_eq!(readable(&long, &Exact::new(&long, Role::File, false)), None);
}

#[test]
fn nobody_waits_long_for_a_plan_that_takes_long_to_read() {
    let marks = "> ".repeat(2_000);

    assert_eq!(within(&marks, Duration::from_millis(1)), None);
}

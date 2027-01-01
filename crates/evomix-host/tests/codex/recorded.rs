//! Sessions of a real Codex 0.179.0, recorded with a separate configuration in an empty folder.
//! Identifiers, paths, names and account details were replaced, and noise was removed. The numbers of
//! the messages in `clientUserMessageId` and `clientId` were added later, because EvoMix did not send
//! them yet. So were `approvalsReviewer` and the model of each text, and `thread/start` lost its `cwd`.
//!
//! For `choices.txt`, `mode.txt`, `settings.txt` and `rerouted.txt`, Codex ran without an account and with
//! a program in the place of the model. In `settings.txt` the client had also declared
//! `experimentalApi`, which EvoMix does not do yet, and that was removed from the first line.

use evomix_host::{Choices, Event, Mode};

use crate::TestResult;
use crate::replay::Talk;

/// The identifier of the session in `recordings/task.txt`.
const TASK: &str = "00000000-0000-7000-8000-000000000001";

/// What was chosen in the recordings that chose something.
fn chosen(mode: Mode) -> Choices {
    Choices {
        mode: Some(mode),
        model: Some("example-model".to_owned()),
        effort: Some("low".to_owned()),
    }
}

fn ready(session: &str) -> Event {
    Event::Ready {
        session: session.to_owned(),
    }
}

fn texts(pieces: &[&str]) -> Vec<Event> {
    let text = |piece: &&str| Event::Text((*piece).to_owned());
    pieces.iter().map(text).collect()
}

fn started(id: &str, tool: &str, input: &str) -> Event {
    Event::ToolStarted {
        id: id.to_owned(),
        tool: tool.to_owned(),
        input: input.to_owned(),
    }
}

fn finished(id: &str, output: &str, failed: bool) -> Event {
    Event::ToolFinished {
        id: id.to_owned(),
        output: output.to_owned(),
        failed,
    }
}

fn changed(path: &str) -> Event {
    Event::FileChanged { path: path.into() }
}

fn usage(input_tokens: u64, output_tokens: u64) -> Event {
    Event::Usage {
        input_tokens,
        output_tokens,
    }
}

fn failed(message: &str) -> Event {
    Event::Failed(message.to_owned())
}

#[test]
fn a_coding_task_runs_from_start_to_finish() -> TestResult {
    let mut talk = Talk::start(None, chosen(Mode::Auto));

    let events = talk.replay(include_str!("recordings/task.txt"))?;

    #[rustfmt::skip]
    let expected = [
        vec![ready(TASK)],
        texts(&["I’", "ll create `", "hello.txt`, run bot", "h requeste", "d commands separatel",
            "y, then upda", "te the fil", "e."]),
        vec![
            started("call-1", "apply_patch", "add /work/hello.txt\nhello\n"),
            finished("call-1", "", false),
            changed("/work/hello.txt"),
            usage(7208, 74),
            started("call-2", "shell", "/bin/zsh -lc 'cat hello.txt'"),
            finished("call-2", "hello\n", false),
            usage(7323, 70),
            started("call-3", "shell", "/bin/zsh -lc 'ls missing-file'"),
            finished("call-3", "ls: missing-file: No such file or directory\n", true),
            usage(7442, 70),
            started("call-4", "apply_patch", "update /work/hello.txt\n@@ -1 +1 @@\n-hello\n+hello world\n"),
            finished("call-4", "", false),
            changed("/work/hello.txt"),
            usage(7570, 62),
        ],
        texts(&["Created `hello.txt`", " with `hello`, ra", "n both commands (`", "ls`", " failed a",
            "s expected), the", "n changed th", "e line to `hello world`."]),
        vec![usage(7673, 29), Event::Waiting],
    ];
    assert_eq!(events, expected.concat());
    assert_eq!((talk.taken, talk.start_again), (2, false));
    Ok(())
}

#[test]
fn a_session_resumes_in_another_process() -> TestResult {
    let mut talk = Talk::start(Some(TASK), chosen(Mode::ReadOnly));

    let events = talk.replay(include_str!("recordings/resume.txt"))?;

    let expected = [
        vec![ready(TASK)],
        texts(&["hell", "o.txt"]),
        vec![usage(8680, 3), Event::Waiting],
    ];
    assert_eq!(events, expected.concat());
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn requests_for_approval_are_declined() -> TestResult {
    let mut talk = Talk::start(None, chosen(Mode::ReadOnly));

    let events = talk.replay(include_str!("recordings/approval.txt"))?;

    #[rustfmt::skip]
    let expected = [
        vec![
            ready("00000000-0000-7000-8000-000000000007"),
            started("call-5", "apply_patch", "add /work/notes.txt\nhi\n"),
            failed("Codex asked to change files, which needs your approval. EvoMix cannot ask you yet, so it declined."),
            finished("call-5", "", true),
            usage(6998, 108),
            started("call-6", "shell", "/bin/zsh -lc 'touch other.txt'"),
            failed("Codex asked to run `/bin/zsh -lc 'touch other.txt'`, which needs your approval. EvoMix cannot ask you yet, so it declined."),
            finished("call-6", "", true),
            usage(7122, 128),
        ],
        texts(&["Both actio", "ns were declined, so neithe", "r `", "notes.txt` nor `othe", "r.tx", "t`",
            " wa", "s create", "d."]),
        vec![usage(7284, 20), Event::Waiting],
    ];
    assert_eq!(events, expected.concat());
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn tools_of_mcp_servers_and_web_searches_are_reported() -> TestResult {
    let mut talk = Talk::start(None, chosen(Mode::ReadOnly));

    let events = talk.replay(include_str!("recordings/tools.txt"))?;

    #[rustfmt::skip]
    let expected = [
        vec![
            ready("00000000-0000-7000-8000-000000000013"),
            usage(7483, 119),
            started("call-7", "echo.say", r#"{"words":"ping"}"#),
            failed("Codex asked: Allow the echo MCP server to run tool \"say\"? EvoMix cannot answer yet, so it declined."),
            finished("call-7", "user rejected MCP tool call", true),
            usage(8024, 53),
            started("search-1", "web_search", "rust 1.0 release date"),
            finished("search-1", "", false),
        ],
        texts(&["The `", "say` tool call was rejecte", "d, but Rust 1.", "0 was released on May ",
            "15, 2015 (", "https://blog.rust-", "lang.org/2015/", "05/15/Rust-", "1.", "0.htm", "l)."]),
        vec![usage(10481, 309), Event::Waiting],
    ];
    assert_eq!(events, expected.concat());
    assert_eq!((talk.taken, talk.start_again), (1, false));
    Ok(())
}

#[test]
fn a_turn_that_fails_is_reported_once() -> TestResult {
    let mut talk = Talk::start(None, Choices::default());

    let events = talk.replay(include_str!("recordings/signed_out.txt"))?;

    let message = "Codex could not sign in.\n\
        Run \"codex login\" in a terminal, or check the key of your provider. \
        Then send the message again.\n\
        unexpected status 401 Unauthorized: Missing bearer or basic authentication in header, \
        url: https://api.openai.com/v1/responses, cf-ray: 0000000000000000-AAA, request id: \
        req_00000000000000000000000000000000";
    let expected = [
        ready("00000000-0000-7000-8000-000000000010"),
        failed(message),
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    assert_eq!((talk.taken, talk.start_again), (1, true));
    Ok(())
}

#[test]
fn a_session_that_cannot_be_resumed_says_why() -> TestResult {
    let lost = "00000000-0000-7000-8000-000000000404";
    let mut talk = Talk::start(Some(lost), Choices::default());

    let events = talk.replay(include_str!("recordings/lost.txt"))?;

    let message = "Codex cannot go on with this session.\n\
        Send the message again, or start a new session.\n\
        no rollout found for thread id 00000000-0000-7000-8000-000000000404";
    assert_eq!(events, [failed(message), Event::Waiting]);
    assert_eq!((talk.taken, talk.start_again), (0, true));
    Ok(())
}

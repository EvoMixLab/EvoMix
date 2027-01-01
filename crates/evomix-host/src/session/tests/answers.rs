//! Answers to requests, as a session passes them on. The agent asks the question that a test names,
//! and its server reports on a channel each line that the agent gets.

use evomix_protocol::{Answer, Value};
use tokio::sync::mpsc;

use super::*;
use crate::AnswerError;

/// Asks `question` when the first line arrives, and ends the turn when `gate` is sent or dropped.
/// Then it reports every line that it gets on `seen`, until its input ends.
async fn ask_then_report(
    question: &'static str,
    gate: oneshot::Receiver<()>,
    seen: mpsc::UnboundedSender<String>,
    incoming: OwnedReadHalf,
    mut outgoing: pipe::Sender,
) -> Result<(), String> {
    let mut lines = BufReader::new(incoming).lines();
    // The first line is the message, which the agent answers with the question.
    lines.next_line().await.map_err(reason)?;
    outgoing
        .write_all(format!("{question}\n").as_bytes())
        .await
        .map_err(reason)?;
    let _ = gate.await;
    outgoing.write_all(b"end\n").await.map_err(reason)?;
    while let Some(line) = lines.next_line().await.map_err(reason)? {
        // The test may have stopped listening.
        let _ = seen.send(line);
    }
    Ok(())
}

/// Starts a session whose agent asks `question` in its first turn. Its lines come on the channel.
async fn asking(
    question: &'static str,
    gate: oneshot::Receiver<()>,
) -> TestResult<(TempDir, Session, mpsc::UnboundedReceiver<String>)> {
    let (seen, reports) = mpsc::unbounded_channel();
    let serve = move |incoming: OwnedReadHalf, outgoing: pipe::Sender| {
        ask_then_report(question, gate, seen, incoming, outgoing)
    };
    let (folder, session) = running_session("hello", serve).await?;
    Ok((folder, session, reports))
}

/// A gate that is open already, so that the turn ends as soon as the agent has asked.
fn open_gate() -> oneshot::Receiver<()> {
    let (go, gate) = oneshot::channel();
    let _ = go.send(());
    gate
}

/// The number of the first request that the session stores.
async fn asked_number(session: &Session) -> TestResult<u64> {
    let mut after = 0;
    loop {
        let batch = in_time(session.events_after(after)).await??;
        let asked = batch
            .iter()
            .find(|entry| matches!(entry.event, Event::Asked { .. }));
        if let Some(asked) = asked {
            return Ok(asked.number);
        }
        after = batch.last().ok_or("the session stores no request")?.number;
    }
}

/// Waits until the agent has ended its turn, so that it takes the next message.
async fn turn_ended(session: &Session) -> TestResult {
    let mut after = 0;
    loop {
        let batch = in_time(session.events_after(after)).await??;
        if batch
            .iter()
            .any(|entry| matches!(entry.event, Event::Waiting))
        {
            return Ok(());
        }
        after = batch.last().ok_or("the session stores no event")?.number;
    }
}

/// What the session has stored so far, without waiting for more.
async fn stored_so_far(session: &Session) -> TestResult<Vec<Event>> {
    let batch = in_time(session.events_after(0)).await??;
    Ok(batch.into_iter().map(|entry| entry.event).collect())
}

/// A refusal without a reason.
fn refusal(goes_on: bool) -> Answer {
    Answer::Refuse {
        reason: None,
        goes_on,
    }
}

/// Answers a request, and fails unless the session takes the answer.
async fn answer_taken(session: &Session, number: u64, answer: Answer) -> TestResult {
    let taken = in_time(session.answer(number, answer)).await?;
    assert!(taken.is_ok(), "{taken:?}");
    Ok(())
}

#[tokio::test]
async fn the_first_answer_counts_and_a_later_one_is_settled() -> TestResult {
    let (_folder, session, _reports) = asking("asked a", open_gate()).await?;
    let number = asked_number(&session).await?;
    answer_taken(&session, number, refusal(true)).await?;

    let again = in_time(session.answer(number, refusal(true))).await?;
    assert!(matches!(again, Err(AnswerError::Settled)), "{again:?}");
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn an_unfit_answer_leaves_the_request_open() -> TestResult {
    let (_folder, session, _reports) = asking("asked a", open_gate()).await?;
    let number = asked_number(&session).await?;

    let allowed = Answer::Allow { grants: Vec::new() };
    let unfit = in_time(session.answer(number, allowed)).await?;
    assert!(matches!(unfit, Err(AnswerError::Unfit(_))), "{unfit:?}");
    answer_taken(&session, number, refusal(true)).await?;
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn the_answer_is_stored_before_the_agent_gets_it() -> TestResult {
    let (_folder, session, mut reports) = asking("asked a", open_gate()).await?;
    let number = asked_number(&session).await?;
    answer_taken(&session, number, refusal(true)).await?;

    let line = in_time(reports.recv())
        .await?
        .ok_or("the agent gets no answer")?;
    assert!(line.starts_with("answer a "), "{line}");
    let stored = stored_so_far(&session).await?;
    assert!(
        stored
            .iter()
            .any(|event| matches!(event, Event::Answered { .. })),
        "{stored:?}"
    );
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn a_reason_reaches_an_agent_that_takes_none_as_a_message_before_the_refusal() -> TestResult {
    let (_folder, session, mut reports) = asking("asked a", open_gate()).await?;
    let number = asked_number(&session).await?;
    // The test agent takes no message while it works, so the reason goes first once its turn has ended.
    turn_ended(&session).await?;
    let reasoned = Answer::Refuse {
        reason: Some("not now".to_owned()),
        goes_on: true,
    };
    answer_taken(&session, number, reasoned).await?;

    let reason = in_time(reports.recv()).await?;
    assert_eq!(reason.as_deref(), Some("not now"));
    let line = in_time(reports.recv())
        .await?
        .ok_or("the agent gets no answer")?;
    assert!(line.starts_with("answer a "), "{line}");
    let stored = stored_so_far(&session).await?;
    let reason_at = stored
        .iter()
        .position(|event| matches!(event, Event::Message { text, .. } if text == "not now"));
    let answered_at = stored
        .iter()
        .position(|event| matches!(event, Event::Answered { .. }));
    assert!(
        matches!((reason_at, answered_at), (Some(reason), Some(answered)) if reason < answered),
        "{stored:?}"
    );
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn a_refusal_that_ends_the_turn_goes_on_while_a_text_is_open() -> TestResult {
    let (go, gate) = oneshot::channel();
    let (_folder, session, _reports) = asking("asked a", gate).await?;
    let number = asked_number(&session).await?;
    // The agent has not taken the text yet, because its turn has not ended.
    answer_taken(&session, number, refusal(false)).await?;

    let stored = stored_so_far(&session).await?;
    let goes_on = stored.iter().any(|event| {
        matches!(
            event,
            Event::Answered {
                answer: Answer::Refuse { goes_on: true, .. },
                ..
            }
        )
    });
    assert!(goes_on, "{stored:?}");
    let _ = go.send(());
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn a_secret_reaches_the_agent_but_is_not_stored() -> TestResult {
    let (_folder, session, mut reports) = asking("secret a", open_gate()).await?;
    let number = asked_number(&session).await?;
    let password = Answer::Reply(vec![Some(Value::Text("hunter2".to_owned()))]);
    answer_taken(&session, number, password).await?;

    let line = in_time(reports.recv())
        .await?
        .ok_or("the agent gets no answer")?;
    assert!(line.contains("hunter2"), "{line}");
    let stored = stored_so_far(&session).await?;
    assert!(
        stored
            .iter()
            .all(|event| !format!("{event:?}").contains("hunter2")),
        "{stored:?}"
    );
    let hidden = stored.iter().any(|event| {
        matches!(
            event,
            Event::Answered {
                answer: Answer::Reply(values),
                ..
            } if matches!(values.as_slice(), [Some(Value::Hidden)])
        )
    });
    assert!(hidden, "{stored:?}");
    in_time(session.stop()).await?;
    Ok(())
}

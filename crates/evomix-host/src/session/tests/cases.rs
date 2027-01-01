//! The cases of sessions whose agent runs as a server. The helpers are in the parent module.

use super::*;

#[tokio::test]
async fn a_conversation_of_two_messages_goes_to_the_same_server() -> TestResult {
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&starts);
    let start = serving(move |incoming, outgoing| {
        counted.fetch_add(1, Ordering::SeqCst);
        echo(incoming, outgoing)
    });
    let (_folder, session) = session_with("one", ready(Ok(start))).await?;

    let first = stored(&session, 5).await?;
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("echo one".to_owned()),
        Event::Taken { through: 1 },
        Event::Waiting,
    ];
    assert_eq!(first, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(6));
    let second = stored(&session, 9).await?;
    // `Taken` names the session's event number of the message, which is 6 for the second message.
    let expected = [
        Event::Message {
            id: MessageId("2".to_owned()),
            text: "two".to_owned(),
            attachments: Vec::new(),
        },
        Event::Text("echo two".to_owned()),
        Event::Taken { through: 6 },
        Event::Waiting,
    ];
    assert_eq!(second[5..], expected);

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all.len(), 10, "{all:?}");
    assert_eq!(all.last(), Some(&Event::Stopped));
    assert_eq!(starts.load(Ordering::SeqCst), 1, "the server started once");
    Ok(())
}

#[tokio::test]
async fn a_message_that_comes_while_the_server_starts_goes_to_it() -> TestResult {
    let (release, released) = oneshot::channel::<Start>();
    let waiting = async move { released.await.map_err(reason) };
    let (_folder, session) = session_with("one", waiting).await?;

    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(3));
    release
        .send(serving(echo))
        .map_err(|_| "the session has ended")?;

    let events = stored(&session, 8).await?;
    let expected = [
        message("1", "one"),
        ready_event(),
        message("2", "two"),
        Event::Text("echo one".to_owned()),
        Event::Taken { through: 1 },
        Event::Text("echo two".to_owned()),
        Event::Taken { through: 3 },
        Event::Waiting,
    ];
    assert_eq!(events, expected);
    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn a_stop_while_a_turn_runs_keeps_everything_the_server_writes() -> TestResult {
    let (_folder, session) = running_session("one", |incoming, mut outgoing| async move {
        until_the_end(incoming).await?;
        for index in 0..1000 {
            let line = format!("{index:04} {}\n", "x".repeat(100));
            outgoing.write_all(line.as_bytes()).await.map_err(reason)?;
        }
        Ok(())
    })
    .await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    let lines: Vec<Event> = (0..1000)
        .map(|index| Event::Text(format!("{index:04} {}", "x".repeat(100))))
        .collect();
    assert_eq!(all.len(), 1003);
    assert_eq!(all[2..1002], lines[..]);
    assert_eq!(all.last(), Some(&Event::Stopped));
    Ok(())
}

#[tokio::test]
async fn a_session_dropped_without_a_stop_ends_the_input_of_its_server() -> TestResult {
    let (seen, end_seen) = oneshot::channel();
    let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
        until_the_end(incoming).await?;
        let _ = seen.send(());
        Ok(())
    })
    .await?;

    drop(session);
    in_time(end_seen).await??;
    Ok(())
}

#[tokio::test]
async fn a_stop_before_the_server_starts_ends_the_run_without_one() -> TestResult {
    let (_keep_waiting, released) = oneshot::channel::<Start>();
    let waiting = async move { released.await.map_err(reason) };
    let (_folder, session) = session_with("one", waiting).await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    assert_eq!(all, [message("1", "one"), ready_event(), Event::Stopped]);
    Ok(())
}

#[tokio::test]
async fn a_server_that_fails_after_a_stop_ends_with_its_reason() -> TestResult {
    let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
        until_the_end(incoming).await?;
        Err("the server could not save its work".to_owned())
    })
    .await?;

    in_time(session.stop()).await?;
    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "the server could not save its work".to_owned(),
        errors: String::new(),
    };
    assert_eq!(all, [message("1", "one"), ready_event(), ended]);
    Ok(())
}

#[tokio::test]
async fn a_server_that_returns_by_itself_ends_after_what_it_wrote() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"bye\n").await.map_err(reason)?;
        Ok(())
    })
    .await?;

    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("bye".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    in_time(session.stop()).await?;
    in_time(session.stop()).await?;
    Ok(())
}

#[tokio::test]
async fn a_server_that_fails_by_itself_ends_with_its_reason() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"half\n").await.map_err(reason)?;
        Err("the connection to the model broke".to_owned())
    })
    .await?;

    let all = all_events(&session).await?;
    let ended = Event::Ended {
        status: "the connection to the model broke".to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("half".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    Ok(())
}

#[tokio::test]
async fn a_server_that_panics_ends_without_the_text_of_the_panic() -> TestResult {
    let (_folder, session) = running_session("one", |_incoming, mut outgoing| async move {
        outgoing.write_all(b"half\n").await.map_err(reason)?;
        panic!("the text of the panic");
    })
    .await?;

    let all = all_events(&session).await?;
    let status = "EvoMix has made a mistake, and Codex has ended.\n\
                  Send a message to start Codex again.";
    let ended = Event::Ended {
        status: status.to_owned(),
        errors: String::new(),
    };
    let expected = [
        message("1", "one"),
        ready_event(),
        Event::Text("half".to_owned()),
        ended,
    ];
    assert_eq!(all, expected);
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, None);
    Ok(())
}

#[tokio::test]
async fn a_server_that_drops_its_input_still_has_everything_it_writes_stored() -> TestResult {
    let long = "x".repeat(1 << 20);
    let (_folder, session) = running_session(&long, |incoming, mut outgoing| async move {
        drop(incoming);
        for index in 0..1000 {
            let line = format!("{index:04} {}\n", "x".repeat(100));
            outgoing.write_all(line.as_bytes()).await.map_err(reason)?;
        }
        Ok(())
    })
    .await?;

    let all = all_events(&session).await?;
    let lines: Vec<Event> = (0..1000)
        .map(|index| Event::Text(format!("{index:04} {}", "x".repeat(100))))
        .collect();
    assert_eq!(all.len(), 1003);
    assert!(all[0] == message("1", &long));
    assert_eq!(all[2..1002], lines[..]);
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    assert_eq!(all[1002], ended);
    Ok(())
}

#[tokio::test]
async fn a_server_that_does_not_read_holds_up_nobody_and_can_be_stopped() -> TestResult {
    let long = "x".repeat(1 << 20);
    let (release, released) = oneshot::channel::<()>();
    let (_folder, session) = running_session(&long, |incoming, mut outgoing| async move {
        let _ = released.await;
        let bytes = until_the_end(incoming).await?;
        let answer = format!("read {}\n", bytes.len());
        outgoing
            .write_all(answer.as_bytes())
            .await
            .map_err(reason)?;
        Ok(())
    })
    .await?;

    // The session takes a message while the server has not read the first one.
    let sent = in_time(session.send(MessageId("2".to_owned()), "two")).await??;
    assert_eq!(sent, Some(3));
    // The stop is taken while the server does not read, and it ends once the server has read.
    let mut stopping = pin!(session.stop());
    assert!(poll_once(stopping.as_mut()).await.is_pending());
    release.send(()).map_err(|()| "the server has ended")?;
    in_time(stopping).await?;

    let all = all_events(&session).await?;
    assert!(all[0] == message("1", &long));
    let read = Event::Text(format!("read {}", long.len() + 1));
    assert_eq!(all[2..], [message("2", "two"), read, Event::Stopped]);
    Ok(())
}

#[tokio::test]
async fn a_stop_that_comes_as_a_server_ends_by_itself_leaves_one_ending() -> TestResult {
    let ended = Event::Ended {
        status: "Codex has ended.".to_owned(),
        errors: String::new(),
    };
    for _ in 0..20 {
        let (_folder, session) = running_session("one", |incoming, _outgoing| async move {
            let mut lines = BufReader::new(incoming).lines();
            lines.next_line().await.map_err(reason)?;
            Ok(())
        })
        .await?;

        in_time(session.stop()).await?;
        let all = all_events(&session).await?;
        let last = all.last().ok_or("there are no events")?;
        assert!(last == &Event::Stopped || last == &ended, "{all:?}");
    }
    Ok(())
}

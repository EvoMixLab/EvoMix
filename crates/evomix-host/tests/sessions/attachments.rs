//! What people attach goes to the agent with its message.

use std::fs;

use evomix_host::{
    AttachError, Attachment, Event, Host, NewSession, SendError, SessionState, Source, StartError,
    Unsendable,
};
use serde_json::json;

use crate::TestResult;
use crate::support::{Computer, events_until, in_time, run_sql, said, send, send_with, until};

/// The beginning of a picture with one pixel.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";

/// Attaches a folder if the name ends with a slash, a picture if it ends with `.png`, or a text.
pub async fn attach(computer: &Computer, host: &Host, name: &str) -> TestResult<Attachment> {
    let path = computer.folder.join(name);
    if name.ends_with('/') {
        fs::create_dir(&path)?;
    } else if name.ends_with(".png") {
        fs::write(&path, PNG)?;
    } else {
        fs::write(&path, "a text")?;
    }
    Ok(host.attach(Source::Path(path)).await?)
}

fn ids(attachments: &[&Attachment]) -> Vec<String> {
    attachments.iter().map(|it| it.id.clone()).collect()
}

/// Where the person has it.
fn own(attachment: &Attachment) -> TestResult<&str> {
    Ok(attachment.path.as_deref().ok_or("it has no path")?)
}

/// Where the host has its copy.
fn copy(computer: &Computer, attachment: &Attachment) -> TestResult<String> {
    let copy = attachment.copy.as_ref().ok_or("it has no copy")?;
    let folder = computer.data().canonicalize()?.join("attachments");
    let path = folder.join(&attachment.id).join(&copy.file);
    assert!(path.is_file(), "{}", path.display());
    Ok(path.display().to_string())
}

#[tokio::test]
async fn codex_gets_pictures_files_and_the_text() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let notes = attach(&computer, &host, "notes.txt").await?;
    let login = attach(&computer, &host, "login.png").await?;
    let design = attach(&computer, &host, "design/").await?;
    let new = NewSession {
        attachments: ids(&[&notes, &login, &design]),
        ..computer.session("s", "say hi")
    };

    host.start(new.clone()).await?;

    until(&host, &new.id, SessionState::Finished, true).await?;
    // This computer lies in the folder for temporary files, so Codex gets the copy of the picture.
    let expected = json!([
        {"type": "localImage", "path": copy(&computer, &login)?},
        {"type": "text", "text": format!("{}\n{}/\nsay hi", own(&notes)?, own(&design)?)},
    ]);
    assert_eq!(computer.inputs()?, [expected]);
    let stored = host.event(&new.id, 1).await?.ok_or("it is not stored")?;
    let message = Event::Message {
        id: new.message,
        text: new.text,
        attachments: vec![notes, login, design],
    };
    assert_eq!(stored.event, message);
    Ok(())
}

#[tokio::test]
async fn a_message_that_waits_keeps_its_attachments() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let notes = attach(&computer, &host, "notes.txt").await?;
    let login = attach(&computer, &host, "login.png").await?;
    // Codex does not say that it has the message.
    let new = NewSession {
        attachments: ids(&[&notes]),
        ..computer.session("s", "overlook")
    };
    host.start(new.clone()).await?;
    in_time(async {
        while computer.inputs()?.is_empty() {
            tokio::task::yield_now().await;
        }
        TestResult::Ok(())
    })
    .await??;
    host.close().await;
    let host = computer.host().await?;

    send_with(&host, &new.id, "2", "say two", &ids(&[&login])).await??;

    until(&host, &new.id, SessionState::Finished, true).await?;
    let first = json!({"type": "text", "text": format!("{}\noverlook", own(&notes)?)});
    let picture = json!({"type": "localImage", "path": copy(&computer, &login)?});
    let second = json!({"type": "text", "text": "say two"});
    assert_eq!(
        computer.inputs()?,
        [json!([first]), json!([first, picture, second])]
    );
    // What was sent stays, whatever the app says.
    host.detach(&login.id).await?;
    assert!(host.keep_attachments(&[]).await.is_empty());
    copy(&computer, &login)?;
    Ok(())
}

#[tokio::test]
async fn the_same_message_needs_the_same_attachments() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let first = attach(&computer, &host, "1.txt").await?;
    let second = attach(&computer, &host, "2.txt").await?;
    let new = NewSession {
        attachments: ids(&[&first, &second]),
        ..computer.session("s", "say hi")
    };
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    // Nobody needs the file for a message that is stored already.
    fs::remove_file(own(&first)?)?;

    host.start(new.clone()).await?;
    let again = send_with(&host, &new.id, "s", "say hi", &new.attachments).await?;
    assert_eq!(again?, 1);
    for others in [
        &[][..],
        &[&second],
        &[&second, &first],
        &[&first, &second, &second],
    ] {
        let attachments = ids(others);
        let result = send_with(&host, &new.id, "s", "say hi", &attachments).await?;
        let is_reused = matches!(result, Err(SendError::Reused { number: 1 }));
        assert!(is_reused, "{attachments:?}: {result:?}");
        let other = NewSession {
            attachments,
            ..new.clone()
        };
        let result = host.start(other).await;
        assert!(matches!(result, Err(StartError::Reused)), "{result:?}");
    }

    let after = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(after, events);
    Ok(())
}

/// Fails to start a session and to send a message in another one, and returns the reason.
async fn refused(
    host: &Host,
    session: &NewSession,
    text: &str,
    attachments: &[String],
) -> TestResult<SendError> {
    let mut new = session.clone();
    new.id.0 += " new";
    (new.text, new.attachments) = (text.to_owned(), attachments.to_vec());
    let started = host.start(new).await.err().ok_or("it has started")?;
    let sent = send_with(host, &session.id, "refused", text, attachments).await?;
    let sent = sent.err().ok_or("it was sent")?;
    assert_eq!(started.to_string(), sent.to_string());
    Ok(sent)
}

#[tokio::test]
async fn a_message_with_too_much_is_not_stored() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let mut many = Vec::new();
    for _ in 0..51 {
        many.push(attach(&computer, &host, "notes.txt").await?.id);
    }
    let pictures = [
        attach(&computer, &host, "1.png").await?.id,
        attach(&computer, &host, "2.png").await?.id,
    ];
    let new = computer.session("s", "say hi");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;

    let too_many = refused(&host, &new, "say ho", &many).await?;
    let is_right = matches!(too_many, SendError::Attachments(Unsendable::TooMany));
    assert!(is_right, "{too_many:?}");
    let large = "UPDATE attachment SET body = json_set(body, '$.size', 50000001) \
                 WHERE body LIKE '%.png%'";
    run_sql(&computer, large).await?;
    let too_large = refused(&host, &new, "say ho", &pictures).await?;
    let is_right = matches!(too_large, SendError::Attachments(Unsendable::TooLarge));
    assert!(is_right, "{too_large:?}");
    // The path of the file has no room any more.
    let longest = "x".repeat(1 << 20);
    let too_long = refused(&host, &new, &longest, &many[..1]).await?;
    assert!(matches!(too_long, SendError::TooLong), "{too_long:?}");

    assert_eq!(host.sessions_after(0).await.sessions.len(), 1);
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(events.last(), Some(&Event::Waiting));
    assert_eq!(
        events
            .iter()
            .filter(|event| **event == said("say hi"))
            .count(),
        1
    );
    assert!(!events.contains(&said("say ho")));
    // As much as is allowed. What was refused can still be sent, and still be taken out.
    send_with(&host, &new.id, "2", "say ho", &many[..50]).await??;
    host.detach(&pictures[0]).await?;
    let gone = refused(&host, &new, "say ho", &pictures).await?;
    assert_is_missing(&gone, &pictures[0]);
    Ok(())
}

fn assert_is_missing(error: &SendError, id: &str) {
    let is_missing = matches!(
        error,
        SendError::Attachments(Unsendable::One {
            id: missing,
            reason: AttachError::Missing,
        }) if missing == id
    );
    assert!(is_missing, "{error:?}");
}

#[tokio::test]
async fn a_message_needs_all_of_its_attachments() -> TestResult {
    let computer = Computer::new(&[])?;
    let host = computer.trusting_host().await?;
    let notes = attach(&computer, &host, "notes.txt").await?;
    let gone = attach(&computer, &host, "gone.txt").await?;
    fs::remove_file(own(&gone)?)?;
    let elsewhere = attach(&computer, &host, "elsewhere.txt").await?;
    let other = NewSession {
        attachments: ids(&[&elsewhere]),
        ..computer.session("other", "say hi")
    };
    host.start(other).await?;
    let new = computer.session("s", "say hi");
    host.start(new.clone()).await?;
    until(&host, &new.id, SessionState::Finished, true).await?;

    for id in [&gone.id, &elsewhere.id, "nothing"] {
        let attachments = [notes.id.clone(), id.to_owned()];
        let error = refused(&host, &new, "say ho", &attachments).await?;
        assert_is_missing(&error, id);
    }

    assert_eq!(host.sessions_after(0).await.sessions.len(), 2);
    send(&host, &new.id, "2", "say ho").await??;
    let events = events_until(&host, &new.id, SessionState::Finished, true).await?;
    assert_eq!(events[5], said("say ho"), "nothing came before it");
    Ok(())
}

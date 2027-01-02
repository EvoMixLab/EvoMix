use super::*;

/// The line of a command that has ended like this.
fn after(outcome: Option<Outcome>) -> RequestLine {
    let line = protocol::RequestLine {
        number: 7,
        topic: Topic::Command,
        summary: "npm test".to_owned(),
        count: 1,
        subagent: Some("Explore".to_owned()),
        server: None,
        outcome,
    };
    line.into()
}

fn grant(kind: GrantKind, texts: &[&str]) -> GrantLine {
    let texts = texts.iter().map(|text| text.to_string()).collect();
    GrantLine { kind, texts }
}

#[test]
fn an_open_request_has_no_outcome() {
    let open = RequestLine {
        number: 7.0,
        topic: RequestTopic::Command,
        summary: "npm test".to_owned(),
        count: 1.0,
        subagent: Some("Explore".to_owned()),
        server: None,
        outcome: None,
        grants: Vec::new(),
        only_subagent: false,
        reason: None,
        replies: Vec::new(),
    };
    assert_eq!(after(None), open);
}

#[test]
fn every_way_to_end_a_request_has_its_name() {
    for (outcome, expected) in [
        (
            Outcome::Withdrawn(Why::Elsewhere),
            RequestOutcome::Elsewhere,
        ),
        (Outcome::Withdrawn(Why::Over), RequestOutcome::Over),
        (Outcome::Withdrawn(Why::Expired), RequestOutcome::Expired),
        (Outcome::NotAnswered, RequestOutcome::NotAnswered),
        (Outcome::Misfit, RequestOutcome::Misfit),
    ] {
        let expected = RequestLine {
            outcome: Some(expected),
            ..after(None)
        };
        assert_eq!(after(Some(outcome)), expected);
    }
}

#[test]
fn what_was_allowed_says_which_rules_and_folders() {
    let folders = || vec!["/code/web-shop".to_owned()];
    let grants = vec![
        Grant::SameCommand { folder: None },
        Grant::SameFiles,
        Grant::SameAddress,
        Grant::SameTool,
        Grant::SameRights,
        Grant::Rules(vec!["Bash(npm test *)".to_owned()]),
        Grant::FileChanges {
            folders: folders(),
            commands: vec!["mkdir".to_owned()],
        },
        Grant::Folders(folders()),
        Grant::MoreFolders(folders()),
    ];
    let line = after(Some(Outcome::Allowed {
        grants,
        only_subagent: true,
    }));

    assert_eq!(line.outcome, Some(RequestOutcome::Allowed));
    assert!(line.only_subagent);
    let (same, others) = line.grants.split_at(5);
    assert_eq!(same, vec![grant(GrantKind::Same, &[]); 5]);
    let expected = [
        grant(GrantKind::Rules, &["Bash(npm test *)"]),
        grant(GrantKind::FileChanges, &["/code/web-shop"]),
        grant(GrantKind::Folders, &["/code/web-shop"]),
        grant(GrantKind::MoreFolders, &["/code/web-shop"]),
    ];
    assert_eq!(others, expected);
}

#[test]
fn a_refusal_keeps_its_reason() {
    let reason = Some("We use pnpm".to_owned());
    let line = after(Some(Outcome::Refused { reason }));

    assert_eq!(line.outcome, Some(RequestOutcome::Refused));
    assert_eq!(line.reason.as_deref(), Some("We use pnpm"));
}

#[test]
fn every_answer_stands_with_its_question() {
    let replies = [
        (protocol::Reply::Nothing, ReplyKind::Nothing, ""),
        (
            protocol::Reply::Words("main".to_owned()),
            ReplyKind::Words,
            "main",
        ),
        (protocol::Reply::YesNo(true), ReplyKind::Yes, ""),
        (protocol::Reply::YesNo(false), ReplyKind::No, ""),
        (protocol::Reply::Hidden, ReplyKind::Hidden, ""),
    ];
    for (reply, kind, words) in replies {
        let question = "Which branch?".to_owned();
        let line = after(Some(Outcome::Replied(vec![(question.clone(), reply)])));

        assert_eq!(line.outcome, Some(RequestOutcome::Replied));
        let words = words.to_owned();
        let expected = Reply {
            question,
            kind,
            words,
        };
        assert_eq!(line.replies, [expected]);
    }
}

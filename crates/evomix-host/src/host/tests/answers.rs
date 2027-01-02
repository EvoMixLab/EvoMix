use evomix_protocol::{About, Answer, Refusals, Request};

use super::*;

#[tokio::test]
async fn a_stored_request_is_read_by_its_number() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let mut journal = journal(&host).await?;
    let request = Request {
        subagent: None,
        call: None,
        reason: None,
        refusals: Refusals::default(),
        about: About::Terminal,
    };
    let asked = Event::Asked {
        id: "a".to_owned(),
        request: Box::new(request.clone()),
    };
    journal.add(vec![asked]);
    assert!(journal.record().await);

    assert_eq!(host.request(&session(), 2).await, Ok(request));
    let not_asked = host.request(&session(), 1).await;
    assert_eq!(not_asked, Err(StoreError::NoRequest { number: 1 }));
    let absent = host.request(&session(), 9).await;
    assert_eq!(absent, Err(StoreError::NoRequest { number: 9 }));
    Ok(())
}

#[tokio::test]
async fn an_answer_to_a_session_without_a_run_is_settled() -> TestResult {
    let folder = tempfile::tempdir()?;
    let host = open(&folder).await?;
    let _journal = journal(&host).await?;

    let answer = Answer::Allow { grants: Vec::new() };
    let result = in_time(host.answer(&session(), 2, answer)).await?;
    assert!(matches!(result, Err(AnswerError::Settled)), "{result:?}");
    Ok(())
}

//! A message and people at one keyboard, in the moments that a real program does not hit for sure.

use super::*;

fn is_back(screen: &Screen) -> bool {
    screen.letter(0, 0).is_some_and(|(letter, _)| letter == '>')
}

#[tokio::test]
async fn no_key_slips_in_when_the_question_is_over() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let view = terminal.open();
    let writing = terminal.take().await;
    let mut question = pin!(writing.give_way(is_back));
    assert!(at_once(question.as_mut()).await.is_none());
    view.input(Input::Keys("1".to_owned()))?;
    assert!(!writing.has_text(), "the answer goes to the program");

    print(&terminal, b">")?;
    view.input(Input::Keys("a".to_owned()))?;
    assert!(writing.has_text(), "nothing has run in between");
    assert!(at_once(question).await.is_some());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_view_that_waits_hears_that_no_text_waits_any_more() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let view = terminal.open();
    let mut writing = Some(terminal.take().await);
    for is_deleted in [true, false] {
        view.input(Input::Keys("a".to_owned()))?;
        let mut frame = view.after(0).await;
        while !frame.text_waits {
            frame = view.after(frame.revision).await;
        }
        let next = timeout(Duration::from_secs(60), view.after(frame.revision));
        let (next, ended) = tokio::join!(next, async {
            sleep(Duration::from_secs(1)).await;
            if is_deleted {
                view.input(Input::Keys("\x7f".to_owned()))
            } else {
                drop(writing.take());
                Ok(())
            }
        });
        ended?;
        assert!(!next?.text_waits);
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn no_view_says_that_text_waits_while_keys_go_to_a_question() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let view = terminal.open();
    let writing = terminal.take().await;
    view.input(Input::Keys("a".to_owned()))?;
    let mut frame = view.after(0).await;
    while !frame.text_waits {
        frame = view.after(frame.revision).await;
    }
    for is_answered in [false, true] {
        let mut question = Box::pin(writing.give_way(is_back));
        assert!(at_once(question.as_mut()).await.is_none());
        let limit = Duration::from_secs(60);
        frame = timeout(limit, view.after(frame.revision)).await?;
        assert!(!frame.text_waits, "the answer does not wait");
        if is_answered {
            print(&terminal, b">")?;
            assert!(at_once(question.as_mut()).await.is_some());
        }
        drop(question);
        frame = timeout(limit, view.after(frame.revision)).await?;
        assert!(frame.text_waits, "what was there before goes on waiting");
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn somebody_who_types_during_a_message_gets_their_size_at_once() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let program = run(&terminal)?;
    let (view, other) = (terminal.open(), terminal.open());
    view.resize(100, 30);
    other.resize(90, 20);
    let _writing = terminal.take().await;
    view.input(Input::Keys("a".to_owned()))?;
    // Much earlier than the views say that the letter waits.
    sleep(Duration::from_millis(200)).await;
    let size = tcgetwinsize(&program)?;
    assert_eq!((size.ws_col, size.ws_row), (100, 30));
    let last_input = terminal.watch(|screen| Some(screen.last_input())).await?;
    assert!(last_input.is_none(), "the program does not have the letter");
    Ok(())
}

#[tokio::test]
async fn a_message_to_an_earlier_program_changes_nothing_in_the_next_one() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _first = run(&terminal)?;
    let late = terminal.take().await;
    let _second = run(&terminal)?;
    let writing = terminal.take().await;
    terminal.open().input(Input::Keys("a".to_owned()))?;
    assert!(writing.has_text() && !late.has_text());
    assert!(late.bytes(b"x".to_vec()).await.is_err());
    assert!(late.finish().await.is_err());
    assert!(writing.has_text(), "it still has the keyboard");
    Ok(())
}

/// Otherwise the message that ends would give away the keyboard of the next one.
#[tokio::test]
async fn the_next_message_begins_only_when_the_keyboard_is_free() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let writing = terminal.take().await;
    let turn = Arc::clone(&terminal.shared.state().running()?.turn);
    let state = terminal.shared.state();
    let ending = thread::spawn(move || drop(writing));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(turn.available_permits(), 0, "nobody has freed it yet");
    drop(state);
    ending.join().map_err(|_| "the thread has failed")?;
    assert_eq!(turn.available_permits(), 1);
    Ok(())
}

/// A box that is wrapped anew looks as if it were gone, as when a question opens.
#[tokio::test(start_paused = true)]
async fn after_a_new_size_a_message_waits_until_the_program_has_drawn_again() -> TestResult {
    let terminal = Terminal::new(OPTIONS);
    let _program = run(&terminal)?;
    let view = terminal.open();
    let writing = terminal.take().await;
    let half_a_second = Duration::from_millis(500);
    let columns = |screen: &Screen| Some(screen.columns());

    view.resize(30, 5);
    sleep(Duration::from_millis(1)).await;
    assert!(!writing.until(|_| true, half_a_second).await);
    assert!(
        timeout(half_a_second / 2, terminal.watch(columns))
            .await
            .is_err()
    );
    let mut question = pin!(writing.give_way(|_| true));
    assert!(at_once(question.as_mut()).await.is_none());
    print(&terminal, b"x")?;
    assert!(at_once(question).await.is_some());
    assert!(at_once(terminal.watch(columns)).await == Some(Ok(30)));

    // Not every program draws again.
    view.resize(40, 5);
    sleep(Duration::from_millis(200)).await;
    assert!(
        timeout(half_a_second, terminal.watch(columns))
            .await
            .is_err()
    );
    assert!(timeout(half_a_second, terminal.watch(columns)).await? == Ok(40));

    view.resize(50, 5);
    sleep(Duration::from_millis(200)).await;
    let mut question = pin!(writing.give_way(|_| true));
    assert!(timeout(half_a_second, question.as_mut()).await.is_err());
    assert!(timeout(half_a_second, question).await? == Ok(()));
    Ok(())
}

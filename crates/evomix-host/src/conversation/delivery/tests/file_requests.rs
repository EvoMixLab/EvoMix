//! What the disk says about a request to change files decides whether the agent gets it.

use super::*;
use crate::disk::Refusal;
use evomix_protocol::{Action, EditKind, FileEdit};

#[test]
fn a_request_to_change_files_the_disk_did_not_look_at_is_refused() {
    let mut delivery = asked::<false>("go");
    let failure = Event::Failed(
        "Codex wants to change files, and EvoMix did not look at your disk for it.\n\
         EvoMix refused it."
            .to_owned(),
    );
    assert_eq!(
        delivery.receive("ask files a"),
        reaction(
            ["answer a Refuse { reason: None, goes_on: true }"],
            [failure]
        )
    );
}

#[test]
fn a_refusal_that_the_agent_cannot_take_stops_the_agent() {
    let mut delivery = asked::<false>("go");
    let failure = Event::Failed(
        "Codex wants to change files, and EvoMix did not look at your disk for it.\n\
         EvoMix could not refuse it, so it stopped Codex.\n\
         Send a message to start Codex again."
            .to_owned(),
    );
    let unsupported =
        Event::Failed("Codex does not take answers yet.\nThe answer was not passed on.".to_owned());
    let stopped = Reaction {
        stop: true,
        ..reaction([], [failure, unsupported])
    };
    assert_eq!(delivery.receive("ask files unanswerable"), stopped);
}

#[test]
fn a_request_the_disk_did_not_answer_for_is_refused_with_that_reason() {
    let mut delivery = asked::<false>("go");
    let step = delivery.parse("ask files a");
    let checked = Checked::from([(
        "a".to_owned(),
        Err(Refusal::Reason(
            "your disk did not answer EvoMix in time".to_owned(),
        )),
    )]);
    let failure = Event::Failed(
        "Codex wants to change files, and your disk did not answer EvoMix in time.\n\
         EvoMix refused it."
            .to_owned(),
    );
    assert_eq!(
        delivery.take(step, checked),
        reaction(
            ["answer a Refuse { reason: None, goes_on: true }"],
            [failure]
        )
    );
}

#[test]
fn a_request_to_change_files_the_disk_checked_goes_on_with_what_the_disk_said() {
    let mut delivery = asked::<false>("go");
    let step = delivery.parse("ask files a");
    let edit = FileEdit {
        path: "/a".to_owned(),
        leads_to: None,
        is_outside: false,
        kind: EditKind::Create,
        difference: "@@ -0,0 +1 @@\n+one\n".to_owned(),
        not_compared: None,
    };
    let checked = Checked::from([("a".to_owned(), Ok(Action::Files(vec![edit.clone()])))]);
    assert_eq!(
        delivery.take(step, checked),
        reaction([], [asked_with_action("a", Action::Files(vec![edit]))])
    );
}

#[test]
fn a_request_too_big_once_the_disk_has_filled_it_in_is_refused_as_too_big() {
    let mut delivery = asked::<false>("go");
    let step = delivery.parse("ask files a");
    // Each control character takes six bytes in the stored request. The changes that the disk
    // checked are 6 MiB, and the stored request is about 36 MiB.
    let edit = FileEdit {
        path: "/a".to_owned(),
        leads_to: None,
        is_outside: false,
        kind: EditKind::Create,
        difference: "\u{1}".repeat(6 << 20),
        not_compared: None,
    };
    let checked = Checked::from([("a".to_owned(), Ok(Action::Files(vec![edit])))]);
    let failure = Event::Failed(
        "Codex asked for something that is too big to show.\nEvoMix refused it.".to_owned(),
    );
    assert_eq!(
        delivery.take(step, checked),
        reaction(
            ["answer a Refuse { reason: None, goes_on: true }"],
            [failure]
        )
    );
}

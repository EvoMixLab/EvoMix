//! A request to change files is refused until the host can compare the change with the disk.

use super::*;

#[test]
fn a_request_to_change_files_is_refused_and_a_failure_takes_its_place() {
    let mut delivery = asked::<false>("go");
    let failure = Event::Failed(
        "Codex wants to change files, and EvoMix cannot compare that with your disk yet.\n\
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
        "Codex wants to change files, and EvoMix cannot compare that with your disk yet.\n\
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

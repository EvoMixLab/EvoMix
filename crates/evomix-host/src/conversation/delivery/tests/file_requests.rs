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

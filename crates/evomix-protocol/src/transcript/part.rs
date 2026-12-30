use super::fold::ends_answer;
use crate::{Event, SessionEvent};

/// The place of the first event whose row needs nothing from before these events, which holds for all
/// rows after it, too. Returns the number of events if there is none.
pub fn beginning(events: &[SessionEvent]) -> usize {
    if events.first().is_some_and(|first| first.number == 1) {
        return 0;
    }
    // An answer from further up goes on until an event ends it.
    let mut answer_is_over = false;
    for (index, SessionEvent { event, .. }) in events.iter().enumerate() {
        match event {
            Event::ToolStarted { .. } => return index,
            Event::Message { .. } if answer_is_over => return index,
            Event::Message { .. } if !answer_can_go_on(&events[index..]) => return index,
            event if answer_is_over && has_text(event) => return index,
            _ => answer_is_over |= ends_answer(event),
        }
    }
    events.len()
}

/// An empty text shows nothing.
fn has_text(event: &Event) -> bool {
    matches!(event, Event::Text(text) if !text.is_empty())
}

/// Whether the answer from before these events goes on in them, or still can after them.
fn answer_can_go_on(events: &[SessionEvent]) -> bool {
    let is_decisive = |event: &&Event| has_text(event) || ends_answer(event);
    let decisive = events.iter().map(|event| &event.event).find(is_decisive);
    !decisive.is_some_and(ends_answer)
}

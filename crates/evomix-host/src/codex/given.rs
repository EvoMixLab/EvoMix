use std::mem::replace;
use std::ops::RangeInclusive;

use super::hook::Hook;
use crate::agent::blocked;
use crate::{AgentKind, Event};

/// The texts that Codex got, in the order in which it got them.
#[derive(Default)]
pub struct Given {
    /// Those that Codex still has to deal with, and those behind them.
    texts: Vec<Text>,
    /// The turns that ended while Codex still had to say which turn some text belongs to.
    over: Vec<String>,
    /// The first text that Codex has dropped.
    dropped: Option<u64>,
    /// The text that the person's hooks look at. None if it did not come from here.
    shown: Option<u64>,
    /// Whether they have begun with it, and none of them is done yet.
    hooks_begin: bool,
}

struct Text {
    /// The numbers of its messages. The last one names it.
    messages: RangeInclusive<u64>,
    request: u64,
    turn: Option<String>,
    /// Whether hooks have looked at it.
    is_seen: bool,
    /// What a hook said when it blocked it. That the turn leaves it out shows only later.
    blocked: Option<String>,
    /// `Taken` or `Blocked`, as soon as that is known.
    fate: Option<Event>,
}

impl Given {
    pub fn add(&mut self, messages: RangeInclusive<u64>, request: u64) {
        self.texts.push(Text {
            messages,
            request,
            turn: None,
            is_seen: false,
            blocked: None,
            fate: None,
        });
    }

    /// Codex has dealt with every text.
    pub fn is_done(&self) -> bool {
        self.texts.iter().all(|text| text.fate.is_some())
    }

    /// Codex says which turn a text belongs to. False if that turn is over and has dropped it.
    pub fn accepted(&mut self, request: u64, turn: String) -> bool {
        if self.over.contains(&turn) {
            return self.leave_out(|text| text.request == request);
        }
        if let Some(text) = self.texts.iter_mut().find(|text| text.request == request) {
            text.turn = Some(turn);
        }
        true
    }

    /// A turn shows its texts to the hooks one after the other. All hooks begin with a text before the
    /// first of them is done with it.
    pub fn hook(&mut self, hook: Hook) {
        match hook {
            Hook::Begins(turn) => {
                if !replace(&mut self.hooks_begin, true) {
                    self.shown = self.show_next(&turn);
                }
            }
            Hook::IsDone(blocked) => {
                self.hooks_begin = false;
                let is_shown = |text: &&mut Text| Some(text.number()) == self.shown;
                // The first reason counts, and a hook can block a text without one.
                if let Some(said) = blocked
                    && let Some(text) = self.texts.iter_mut().find(is_shown)
                    && text.blocked.as_deref().is_none_or(str::is_empty)
                {
                    text.blocked = Some(said);
                }
            }
        }
    }

    fn show_next(&mut self, turn: &str) -> Option<u64> {
        let is_next =
            |text: &&mut Text| !text.is_seen && text.fate.is_none() && text.may_be_in(turn);
        let next = self.texts.iter_mut().find(is_next)?;
        next.is_seen = true;
        Some(next.number())
    }

    pub fn refused(&mut self, request: u64) {
        self.drop_all(|text| text.request == request);
    }

    /// A turn adds this text to the conversation of Codex. False if it has dropped others, because a
    /// turn goes through its texts in order.
    pub fn noted(&mut self, number: u64, turn: &str) -> bool {
        let Some(text) = self.texts.iter_mut().find(|text| text.number() == number) else {
            return true;
        };
        text.fate = Some(Event::Taken { through: number });
        self.leave_out(|text| text.number() < number && text.is_in(turn))
    }

    /// A turn is over. False if it has dropped one of its texts.
    pub fn ended(&mut self, turn: &str) -> bool {
        let has_all = self.leave_out(|text| text.is_in(turn));
        if self.texts.iter().any(|text| text.turn.is_none()) {
            self.over.push(turn.to_owned());
        }
        has_all
    }

    /// What has become of the next texts.
    ///
    /// The host takes this to be true for all texts up to that number. So a text waits here until
    /// Codex has dealt with those before it, and nothing is told after a dropped one.
    pub fn settled(&mut self) -> Vec<Event> {
        let texts = self.texts.iter();
        let settled = texts.take_while(|text| text.fate.is_some()).count();
        let settled = self.texts.drain(..settled);
        let dropped = self.dropped.unwrap_or(u64::MAX);
        let settled = settled.filter(|text| text.number() < dropped);
        settled.filter_map(|text| text.fate).collect()
    }

    /// A turn does not note these texts any more. False if it has dropped one that no hook has blocked.
    fn leave_out(&mut self, is_left_out: impl Fn(&Text) -> bool) -> bool {
        let is_open = |text: &&mut Text| text.fate.is_none() && is_left_out(text);
        for text in self.texts.iter_mut().filter(is_open) {
            let said = text.blocked.take();
            text.fate = said.map(|said| blocked(AgentKind::Codex, &text.messages, &said));
        }
        self.drop_all(is_left_out)
    }

    /// False if there was a text to drop.
    fn drop_all(&mut self, is_dropped: impl Fn(&Text) -> bool) -> bool {
        let is_dropped = |text: &mut Text| text.fate.is_none() && is_dropped(text);
        let dropped = self.texts.extract_if(.., is_dropped);
        let first = dropped.map(|text| text.number()).min();
        self.dropped = self.dropped.into_iter().chain(first).min();
        first.is_none()
    }
}

impl Text {
    fn number(&self) -> u64 {
        *self.messages.end()
    }

    fn is_in(&self, turn: &str) -> bool {
        self.turn.as_deref() == Some(turn)
    }

    /// Codex can work on a text before it says which turn it belongs to.
    fn may_be_in(&self, turn: &str) -> bool {
        self.turn.is_none() || self.is_in(turn)
    }
}

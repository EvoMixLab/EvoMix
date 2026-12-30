use crate::Event;

/// The texts that Codex got, in the order in which it got them.
#[derive(Default)]
pub struct Given {
    /// Those that Codex still has to deal with, and those behind them.
    texts: Vec<Text>,
    /// The turns that ended while Codex still had to say which turn some text belongs to.
    over: Vec<String>,
    /// The first text that Codex has dropped.
    dropped: Option<u64>,
    /// The turn in which a hook has blocked a text, and why. The turn leaves that text out.
    blocked: Option<(String, String)>,
}

struct Text {
    number: u64,
    request: u64,
    turn: Option<String>,
    /// `Taken` or `Blocked`, as soon as that is known.
    fate: Option<Event>,
}

impl Given {
    pub fn add(&mut self, number: u64, request: u64) {
        self.texts.push(Text {
            number,
            request,
            turn: None,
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
            return self.leave_out(&turn, |text| text.request == request);
        }
        if let Some(text) = self.texts.iter_mut().find(|text| text.request == request) {
            text.turn = Some(turn);
        }
        true
    }

    pub fn blocked(&mut self, turn: String, reason: String) {
        self.blocked = Some((turn, reason));
    }

    pub fn refused(&mut self, request: u64) {
        self.drop_all(|text| text.request == request);
    }

    /// A turn adds this text to the conversation of Codex. False if it has dropped others, because a
    /// turn goes through its texts in order.
    pub fn noted(&mut self, number: u64, turn: &str) -> bool {
        let Some(text) = self.texts.iter_mut().find(|text| text.number == number) else {
            return true;
        };
        text.fate = Some(Event::Taken { through: number });
        self.leave_out(turn, |text| text.number < number && text.is_in(turn))
    }

    /// A turn is over. False if it has dropped one of its texts.
    pub fn ended(&mut self, turn: &str) -> bool {
        let has_all = self.leave_out(turn, |text| text.is_in(turn));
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
        let settled = settled.filter(|text| text.number < dropped);
        settled.filter_map(|text| text.fate).collect()
    }

    /// This turn does not note these texts any more. False if it has dropped them, and no hook has
    /// blocked them.
    fn leave_out(&mut self, turn: &str, is_left_out: impl Fn(&Text) -> bool) -> bool {
        let texts = self.texts.iter_mut();
        let mut left_out = texts
            .filter(|text| text.fate.is_none() && is_left_out(text))
            .peekable();
        if left_out.peek().is_none() {
            return true;
        }
        let Some((_, reason)) = self.blocked.take_if(|(blocked, _)| blocked == turn) else {
            self.drop_all(is_left_out);
            return false;
        };
        for text in left_out {
            text.fate = Some(Event::Blocked {
                through: text.number,
                reason: reason.clone(),
            });
        }
        true
    }

    fn drop_all(&mut self, is_dropped: impl Fn(&Text) -> bool) {
        let is_dropped = |text: &mut Text| text.fate.is_none() && is_dropped(text);
        let dropped = self.texts.extract_if(.., is_dropped);
        let first = dropped.map(|text| text.number).min();
        self.dropped = self.dropped.into_iter().chain(first).min();
    }
}

impl Text {
    fn is_in(&self, turn: &str) -> bool {
        self.turn.as_deref() == Some(turn)
    }
}

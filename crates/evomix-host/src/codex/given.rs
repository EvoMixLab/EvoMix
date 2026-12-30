/// The texts that Codex got and has not added to its conversation yet, in the order in which it got
/// them.
#[derive(Default)]
pub struct Given {
    texts: Vec<Text>,
    /// The turns that ended while Codex still had to say which turn some text belongs to.
    over: Vec<String>,
    /// The first text that Codex has dropped.
    dropped: Option<u64>,
}

struct Text {
    number: u64,
    request: u64,
    turn: Option<String>,
}

impl Given {
    pub fn add(&mut self, number: u64, request: u64) {
        self.texts.push(Text {
            number,
            request,
            turn: None,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// Codex says which turn a text belongs to. Returns false if that turn ended without the text.
    pub fn accepted(&mut self, request: u64, turn: String) -> bool {
        if self.over.contains(&turn) {
            return !self.drop_all(|text| text.request == request);
        }
        if let Some(text) = self.texts.iter_mut().find(|text| text.request == request) {
            text.turn = Some(turn);
        }
        true
    }

    pub fn refused(&mut self, request: u64) {
        self.drop_all(|text| text.request == request);
    }

    /// Codex has come to this text. It goes through them in order, so it has left out those before.
    /// Returns false if there are any.
    pub fn reached(&mut self, number: u64) -> bool {
        let is_ours = self.texts.iter().any(|text| text.number == number);
        !(is_ours && self.drop_all(|text| text.number < number))
    }

    /// Codex has added a text to its conversation. Returns whether it counts as taken. The host counts
    /// in order, so it would take a text after a dropped one for the dropped one.
    pub fn noted(&mut self, number: u64) -> bool {
        let Some(index) = self.texts.iter().position(|text| text.number == number) else {
            return false;
        };
        self.texts.remove(index);
        self.dropped.is_none_or(|dropped| number < dropped)
    }

    /// A turn is over. Returns false if it ended without one of its texts.
    pub fn ended(&mut self, turn: &str) -> bool {
        let left_out = self.drop_all(|text| text.turn.as_deref() == Some(turn));
        if self.texts.iter().any(|text| text.turn.is_none()) {
            self.over.push(turn.to_owned());
        }
        !left_out
    }

    /// Codex does not take these texts. Returns whether there are any.
    fn drop_all(&mut self, is_dropped: impl Fn(&Text) -> bool) -> bool {
        let dropped = self.texts.extract_if(.., |text| is_dropped(text));
        let first = dropped.map(|text| text.number).min();
        self.dropped = self.dropped.into_iter().chain(first).min();
        first.is_some()
    }
}

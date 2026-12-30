/// The texts that Codex got, in the order in which it got them.
#[derive(Default)]
pub struct Given {
    /// Those that Codex still has to deal with, and those behind them.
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
    /// Codex has added it to its conversation.
    is_noted: bool,
}

impl Given {
    pub fn add(&mut self, number: u64, request: u64) {
        self.texts.push(Text {
            number,
            request,
            turn: None,
            is_noted: false,
        });
    }

    /// Codex has noted or dropped every text.
    pub fn is_done(&self) -> bool {
        self.texts.iter().all(|text| text.is_noted)
    }

    /// Codex says which turn a text belongs to. False if that turn is over and has left it out.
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

    /// A turn has come to this text. False if it has left out others, because a turn goes through
    /// its texts in order.
    pub fn reached(&mut self, number: u64, turn: &str) -> bool {
        let is_ours = self.texts.iter().any(|text| text.number == number);
        !(is_ours && self.drop_all(|text| text.number < number && text.is_in(turn)))
    }

    /// Codex has added a text to its conversation. Returns how many more count as taken.
    ///
    /// The host only learns this number, so a text waits until those before it are noted, too. After
    /// a dropped one it does not count at all.
    pub fn noted(&mut self, number: u64) -> usize {
        for text in &mut self.texts {
            text.is_noted |= text.number == number;
        }
        let noted = self.texts.iter().take_while(|text| text.is_noted).count();
        let dropped = self.dropped.unwrap_or(u64::MAX);
        let noted = self.texts.drain(..noted);
        noted.filter(|text| text.number < dropped).count()
    }

    /// A turn is over. False if it has left out one of its texts.
    pub fn ended(&mut self, turn: &str) -> bool {
        let left_out = self.drop_all(|text| text.is_in(turn));
        if self.texts.iter().any(|text| text.turn.is_none()) {
            self.over.push(turn.to_owned());
        }
        !left_out
    }

    /// Codex does not note these texts any more. False if there are none.
    fn drop_all(&mut self, is_dropped: impl Fn(&Text) -> bool) -> bool {
        let is_dropped = |text: &mut Text| !text.is_noted && is_dropped(text);
        let dropped = self.texts.extract_if(.., is_dropped);
        let first = dropped.map(|text| text.number).min();
        self.dropped = self.dropped.into_iter().chain(first).min();
        first.is_some()
    }
}

impl Text {
    fn is_in(&self, turn: &str) -> bool {
        self.turn.as_deref() == Some(turn)
    }
}

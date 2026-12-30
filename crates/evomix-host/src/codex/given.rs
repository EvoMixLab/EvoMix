use std::collections::VecDeque;

/// The texts that Codex got, until the turns that they belong to are over.
#[derive(Default)]
pub struct Given {
    texts: VecDeque<Text>,
    /// The turns that ended while Codex still had to say which turn some text belongs to.
    over: Vec<String>,
    /// The request of the first text that Codex has dropped.
    dropped: Option<u64>,
}

struct Text {
    request: u64,
    turn: Option<String>,
    /// Whether Codex has added it to its conversation.
    noted: bool,
}

impl Given {
    pub fn add(&mut self, request: u64) {
        self.texts.push_back(Text {
            request,
            turn: None,
            noted: false,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// Codex says which turn a text belongs to. Returns false if that turn ended without the text.
    pub fn accepted(&mut self, request: u64, turn: String) -> bool {
        let Some(text) = self.texts.iter_mut().find(|text| text.request == request) else {
            return true;
        };
        let lost = self.over.contains(&turn);
        text.turn = Some(turn);
        if lost {
            self.lose(request);
        }
        !lost
    }

    /// Codex has added the next text to its conversation. Returns how many more count as taken.
    pub fn noted(&mut self, turn: String) -> usize {
        let Some(text) = self.texts.iter_mut().find(|text| !text.noted) else {
            return 0;
        };
        text.noted = true;
        text.turn = Some(turn);
        // The host counts in order, so it would take this one for the one that was dropped.
        usize::from(self.dropped.is_none_or(|dropped| text.request < dropped))
    }

    /// A turn is over, and its texts with it. Returns false if it ended without one of them.
    pub fn ended(&mut self, turn: &str) -> bool {
        let belongs = |text: &Text| text.turn.as_deref() == Some(turn);
        let mut texts = self.texts.iter();
        let lost = texts.find(|text| belongs(text) && !text.noted);
        let lost = lost.map(|text| text.request);
        self.texts.retain(|text| !belongs(text));
        if self.texts.iter().any(|text| text.turn.is_none()) {
            self.over.push(turn.to_owned());
        }
        if let Some(request) = lost {
            self.lose(request);
        }
        lost.is_none()
    }

    /// Codex does not take this text.
    pub fn lose(&mut self, request: u64) {
        self.texts.retain(|text| text.request != request);
        let first = self.dropped.map_or(request, |first| first.min(request));
        self.dropped = Some(first);
    }
}

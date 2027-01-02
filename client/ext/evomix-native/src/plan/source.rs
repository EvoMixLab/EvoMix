//! A plan from which one sign after the other is taken.

/// What has come of a plan, and which signs of it people would not see.
pub struct Source<'a> {
    plan: &'a str,
    /// Everything before this place has come.
    at: usize,
    /// How far to the right the block begins.
    column: usize,
    /// Nothing but the signs of quotes and lists has come in this line, so that ">" is one, too.
    is_line_new: bool,
    /// Nothing of the block has come, so that lines can end in front of it.
    is_block_new: bool,
    gone: Vec<usize>,
}

impl<'a> Source<'a> {
    pub fn new(plan: &'a str) -> Self {
        Self {
            plan,
            at: 0,
            column: 0,
            is_line_new: true,
            is_block_new: true,
            gone: Vec::new(),
        }
    }

    /// The places of the signs that people would not see.
    pub fn gone(self) -> Vec<usize> {
        self.gone
    }

    pub fn place(&self) -> usize {
        self.at
    }

    pub fn back_to(&mut self, place: usize) {
        self.at = place;
    }

    /// What has come since this place.
    pub fn since(&self, place: usize) -> &str {
        &self.plan[place..self.at]
    }

    pub fn rest(&self) -> &str {
        &self.plan[self.at..]
    }

    pub fn next(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn last(&self) -> Option<char> {
        self.plan[..self.at].chars().next_back()
    }

    /// Whether the next line begins at most as far to the right as its block.
    pub fn is_in_column(&self) -> bool {
        self.here() <= self.column
    }

    fn here(&self) -> usize {
        self.at - self.plan[..self.at].rfind('\n').map_or(0, |end| end + 1)
    }

    /// People would not see these signs, which have come already.
    pub fn miss_since(&mut self, place: usize, count: usize) {
        self.gone.extend(place..place + count);
    }

    /// People would not see the next sign, if there is one.
    pub fn miss_next(&mut self) {
        let is_sign = |letter: Option<char>| letter.is_some_and(|sign| sign.is_ascii_punctuation());
        let before = self.plan[..self.at].trim_end_matches(|last: char| last.is_alphanumeric());
        // "&amp;" begins with the letter that it stands for.
        if !is_sign(self.next()) && before.ends_with('&') {
            self.at = before.len() - 1;
        }
        if is_sign(self.next()) {
            self.gone.push(self.at);
        }
    }

    pub fn is_blank(&self) -> bool {
        match self.next() {
            Some(' ' | '\t' | '\r') => true,
            Some('\n') => self.is_block_new,
            Some('>') => self.is_line_new,
            _ => false,
        }
    }

    pub fn pass_blank(&mut self) {
        match self.next() {
            // The sign of a quote can also say that something is larger.
            Some('>') => self.gone.push(self.at),
            Some('\n') => self.is_line_new = true,
            _ => {}
        }
        self.at += 1;
    }

    pub fn pass_blanks(&mut self) {
        while self.is_blank() {
            self.pass_blank();
        }
    }

    /// Lines can end before the next letter.
    pub fn expect_block(&mut self) {
        self.is_block_new = true;
    }

    /// Passes also the ends of lines.
    pub fn begin_block(&mut self) {
        self.expect_block();
        self.pass_blanks();
    }

    /// A ">" behind the sign of a list is that of a quote.
    pub fn expect_quote(&mut self) {
        self.is_line_new = true;
    }

    /// Returns how many of these signs have come.
    pub fn pass(&mut self, signs: &[char]) -> usize {
        let mut count = 0;
        while self.rest().starts_with(signs) {
            self.step();
            count += 1;
        }
        count
    }

    pub fn take(&mut self, sign: &str) -> bool {
        let is_next = self.rest().starts_with(sign);
        if is_next {
            sign.chars().for_each(|_| self.step());
        }
        is_next
    }

    fn step(&mut self) {
        if self.is_block_new {
            self.column = self.here();
        }
        (self.is_block_new, self.is_line_new) = (false, false);
        self.at += self.next().map_or(0, char::len_utf8);
    }
}

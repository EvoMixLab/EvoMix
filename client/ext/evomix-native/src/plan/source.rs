//! A plan from which one sign after the other is taken.

use std::cmp::Ordering;
use std::mem;
use std::ops::RangeInclusive;

/// What a plan needs in front of the letter at a place, so that people see all of it.
pub type Added = (usize, &'static str);

/// What has come of a plan, and what it needs.
pub struct Source<'a> {
    plan: &'a str,
    /// Everything before this place has come.
    at: usize,
    /// Everything in the item begins at least this far to the right.
    item_column: usize,
    /// How far to the right the lines of the block can begin.
    columns: RangeInclusive<usize>,
    /// The same for the check box of an item, until its first letter has come.
    check_box: Option<usize>,
    /// Nothing but the signs of quotes and lists has come in this line, so that ">" is one, too.
    is_line_new: bool,
    /// Nothing of the block has come, so that lines can end in front of it.
    is_block_new: bool,
    /// The words are bold already, as in a heading.
    pub is_bold: bool,
    pub is_in_table: bool,
    /// The sign that stands for a dot in the lists of this plan.
    pub dot: Option<char>,
    added: Vec<Added>,
}

impl<'a> Source<'a> {
    pub fn new(plan: &'a str) -> Self {
        Self {
            plan,
            at: 0,
            item_column: 0,
            columns: 0..=0,
            check_box: None,
            is_line_new: true,
            is_block_new: true,
            is_bold: false,
            is_in_table: false,
            dot: None,
            added: Vec::new(),
        }
    }

    pub fn added(self) -> Vec<Added> {
        self.added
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

    /// Where the next letter stands if it begins a line, compared with the lines of its block, or with
    /// its item if it is the first of them.
    pub fn line_begin(&self) -> Ordering {
        if !self.is_line_new {
            return Ordering::Equal;
        }
        let here = self.here();
        if self.is_block_new {
            here.cmp(&self.item_column).min(Ordering::Equal)
        } else if self.columns.contains(&here) {
            Ordering::Equal
        } else {
            here.cmp(self.columns.end())
        }
    }

    /// Goes into the item whose sign has come, and returns where the one around it begins.
    pub fn begin_item(&mut self) -> usize {
        let line = self.rest().lines().next().unwrap_or_default();
        let text = line.trim_start_matches([' ', '\t']);
        let (sign, begin) = (self.here(), self.column(self.at + line.len() - text.len()));
        // Behind more than four blanks stands code, and only the first one belongs to the sign.
        let has_text = !text.is_empty() && begin <= sign + 4;
        mem::replace(
            &mut self.item_column,
            if has_text { begin } else { sign + 1 },
        )
    }

    pub fn end_item(&mut self, around: usize) {
        self.item_column = around;
    }

    /// The lines of an item can stand below its check box, which comes next.
    pub fn expect_check_box(&mut self) {
        self.check_box = Some(self.here());
    }

    fn here(&self) -> usize {
        self.column(self.at)
    }

    /// How far to the right this place in the line is, where a tab leads to the next fourth column as
    /// in Markdown.
    fn column(&self, place: usize) -> usize {
        let line = &self.plan[self.line()..place];
        line.chars().fold(0, |column, letter| match letter {
            '\t' => (column / 4 + 1) * 4,
            _ => column + 1,
        })
    }

    fn line(&self) -> usize {
        self.plan[..self.at].rfind('\n').map_or(0, |end| end + 1)
    }

    /// People would not see these signs, which have come already.
    pub fn miss_since(&mut self, place: usize, count: usize) {
        self.added
            .extend((place..place + count).map(|sign| (sign, "\\")));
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
            self.added.push((self.at, "\\"));
        }
    }

    /// The next line would be a part of what stands above it, unless the signs that are missing there
    /// already change that.
    pub fn part_line(&mut self) {
        if self.added.is_empty() {
            self.added.push((self.line(), "\n"));
        }
    }

    /// Gives an address that has come since this place a second pair of angle brackets, which shows.
    pub fn frame_since(&mut self, place: usize) {
        self.added.extend([(place, "\\<"), (self.at, ">")]);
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
            Some('>') => self.miss_next(),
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
            let here = self.here();
            self.columns = self.check_box.take().unwrap_or(here)..=here;
        }
        let letter = self.next();
        // Code can go on in the next line.
        (self.is_block_new, self.is_line_new) = (false, letter == Some('\n'));
        self.at += letter.map_or(0, char::len_utf8);
    }
}

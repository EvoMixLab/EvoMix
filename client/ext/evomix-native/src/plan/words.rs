//! Reads the words of a plan next to what Markdown makes of them.

use std::cmp::Ordering;
use std::mem;

use nsh_base::text_view::Inline;

use super::seen::{Lost, Seen, form, sign};
use super::source::Source;

/// Other words in angle brackets are no addresses, as in "Vec<http::Header>".
const ADDRESSES: [&str; 3] = ["https://", "http://", "mailto:"];

/// Each part of a text takes what it comes from.
impl Source<'_> {
    pub fn inlines(&mut self, content: &[Inline]) -> Seen {
        content.iter().try_for_each(|inline| self.inline(inline))
    }

    fn inline(&mut self, inline: &Inline) -> Seen {
        if let Inline::Text { text } = inline {
            return self.words(text);
        }
        self.pass_blanks();
        self.begin_line()?;
        match inline {
            Inline::Code { code } => self.code(code),
            Inline::Strong { content } => self.bold(content),
            // macOS has no slanted Chinese letters, and "*log*" can stand for the names of files.
            Inline::Emphasis { content } => self.between(1, content),
            // All words of an item that is done are struck through.
            Inline::Strikethrough { content } => self.between(2, content),
            Inline::Link { url, content, .. } => self.link(url, content),
            Inline::Break => self.line_end(),
            _ => Err(Lost::Sign),
        }
    }

    pub fn words(&mut self, shown: &str) -> Seen {
        // A tab far to the right is drawn as nothing, and the words around it seem to be one.
        form(!shown.contains('\t'))?;
        let mut letters = shown.chars().filter(|letter| *letter != ' ');
        letters.try_for_each(|letter| self.letter(letter))
    }

    pub fn lines(&mut self, code: &str) -> Seen {
        let mut letters = code.chars().filter(|letter| !letter.is_ascii_whitespace());
        letters.try_for_each(|letter| {
            self.expect_block();
            self.letter(letter)
        })
    }

    fn letter(&mut self, letter: char) -> Seen {
        // A line can begin with ">", too.
        while !self.rest().starts_with(letter) && self.is_blank() {
            self.pass_blank();
        }
        self.begin_line()?;
        let begin = self.place();
        let has_sign = letter != '\\' && self.take("\\");
        // In a table, there is no other way to write a "|".
        if has_sign && !(self.is_in_table && letter == '|') {
            self.miss_since(begin, 1);
        }
        sign(self.take(letter.encode_utf8(&mut [0; 4])))
    }

    fn code(&mut self, code: &str) -> Seen {
        let begin = self.place();
        let signs = self.pass(&['`']);
        let is_seen = self.words(code).is_ok() && {
            self.pass_blanks();
            self.begin_line().is_ok() && self.pass(&['`']) == signs
        };
        if !is_seen {
            // Within code, a "\" would show, so only the sign in front can have one.
            self.back_to(begin);
        }
        sign(is_seen)
    }

    /// Words that are bold without stars. Those around all of them say nothing else.
    pub fn bold_text(&mut self, content: &[Inline]) -> Seen {
        self.is_bold = !matches!(content, [Inline::Strong { .. }]);
        let seen = self.inlines(content);
        self.is_bold = false;
        seen
    }

    /// Bold letters show that there were stars, unless these belong to a name such as "**/tmp/**".
    fn bold(&mut self, content: &[Inline]) -> Seen {
        let begin = self.place();
        let is_alone = is_end(self.last(), "([|>");
        sign(self.take("**") || self.take("__"))?;
        let has_stars = self.since(begin) == "**" && self.next() != Some('/');
        let words = self.place();
        let was_bold = mem::replace(&mut self.is_bold, true);
        let seen = self.inlines(content);
        self.is_bold = was_bold;
        seen?;
        let has_letters = self.since(words).contains(char::is_alphanumeric);
        let has_others = content
            .iter()
            .any(|inline| matches!(inline, Inline::Strong { .. }));
        let stands_out = has_letters && !was_bold && !has_others;
        let is_bold = has_stars && self.last() != Some('/') && stands_out;
        sign(self.take("**") || self.take("__"))?;
        // A dot can end a sentence, and it can begin the next part of a name.
        let rest = self
            .rest()
            .trim_start_matches(['.', ',', ':', ';', '!', '?']);
        if !(is_alone && is_bold && is_end(rest.chars().next(), ")]|\"'-")) {
            self.miss_since(begin, 2);
        }
        Ok(())
    }

    /// Words between signs that people would not see.
    fn between(&mut self, count: usize, content: &[Inline]) -> Seen {
        let begin = self.place();
        let marks = ["*", "_", "~~"];
        sign(marks.iter().any(|mark| self.take(mark)))?;
        self.miss_since(begin, count);
        self.inlines(content)?;
        sign(marks.iter().any(|mark| self.take(mark)))
    }

    /// People have to see where a link leads, so its words can only be its address.
    fn link(&mut self, address: &str, content: &[Inline]) -> Seen {
        let begin = self.place();
        if self.take("[") {
            self.miss_since(begin, 1);
            self.inlines(content)?;
            return form(self.take("](") && self.take(address) && self.take(")"));
        }
        let is_in_signs = self.take("<");
        let words = self.place();
        self.inlines(content)?;
        // Nobody writes the "mailto:" of an address, and few people write "http://".
        form(address.ends_with(self.since(words)))?;
        if !is_in_signs {
            return Ok(());
        }
        form(self.take(">"))?;
        if ADDRESSES.iter().any(|begin| address.starts_with(begin)) {
            self.frame_since(begin);
        } else {
            self.miss_since(begin, 1);
        }
        Ok(())
    }

    /// The end of a line within a paragraph.
    fn line_end(&mut self) -> Seen {
        let begin = self.place();
        if self.take("\\") {
            self.miss_since(begin, 1);
            self.pass_blanks();
        }
        form(self.next() == Some('\n'))?;
        self.pass_blank();
        Ok(())
    }

    pub fn begin_line(&self) -> Seen {
        match self.line_begin() {
            // Markdown also takes a line below an item for a part of it.
            Ordering::Less => Err(Lost::Line),
            // It leaves out these blanks, and with them that the line belongs to the one above.
            Ordering::Greater => Err(Lost::Form),
            Ordering::Equal => Ok(()),
        }
    }
}

/// Whether bold words can end beside this letter.
fn is_end(letter: Option<char>, signs: &str) -> bool {
    letter.is_none_or(|letter| {
        // Chinese and Japanese have no blanks between words.
        letter.is_ascii_whitespace() || !letter.is_ascii() || signs.contains(letter)
    })
}

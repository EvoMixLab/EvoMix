//! Reads a plan next to what Markdown makes of it.

use nsh_base::text_view::{Block, CodeBlock, Document, Inline, ListItem, Table, TableCell};

use super::source::Source;

/// So wide, in points, is a plan in the smallest window.
const ROOM: usize = 288;
/// A text needs so much of it, and so does a column of a table, half of it for its frame.
const TEXT: usize = 168;
const COLUMN: usize = 48;
/// So far to the right begins what is in a list, and so much further for each digit more of a number.
const LIST: usize = 21;
const DIGIT: usize = 11;

/// Why people would not see all of a plan.
enum Lost {
    /// The next sign is gone. With a "\" in front of it, it would stay.
    Sign,
    /// A "\" does not bring back what is missing, such as room for a table.
    Form,
}

type Seen = Result<(), Lost>;

/// Whether people see all of a plan. They know the signs of headings, lists, code, tables, lines and
/// bold words from how these look. Returns the places of other signs that are gone, as far as it has
/// come.
pub fn shows_all(plan: &str, document: &Document) -> Result<(), Vec<usize>> {
    let mut source = Source::new(plan);
    let seen = source.document(document);
    if matches!(seen, Err(Lost::Sign)) {
        source.miss_next();
    }
    let gone = source.gone();
    if seen.is_ok() && gone.is_empty() {
        Ok(())
    } else {
        Err(gone)
    }
}

/// Each part of the document takes what it comes from.
impl Source<'_> {
    fn document(&mut self, document: &Document) -> Seen {
        self.blocks(&document.blocks, 0)?;
        self.begin_block();
        sign(self.rest().is_empty())
    }

    fn blocks(&mut self, blocks: &[Block], inset: usize) -> Seen {
        form(inset + TEXT <= ROOM)?;
        blocks.iter().try_for_each(|block| self.block(block, inset))
    }

    fn block(&mut self, block: &Block, inset: usize) -> Seen {
        self.expect_block();
        match block {
            Block::Paragraph { content, .. } => self.inlines(content),
            Block::Heading { content, .. } => self.heading(content),
            Block::List {
                ordered,
                start,
                items,
                ..
            } => self.list(ordered.then_some(*start as usize), items, inset),
            // Its signs pass with the blanks.
            Block::Blockquote { children, .. } => self.blocks(children, inset),
            Block::CodeBlock(code) => self.code_block(code),
            Block::Table(table) => self.table(table, inset),
            Block::Rule => {
                self.pass_blanks();
                form(self.pass(&['-', '*', '_', ' ', '\t']) > 2)
            }
            _ => Err(Lost::Form),
        }
    }

    fn heading(&mut self, content: &[Inline]) -> Seen {
        self.pass_blanks();
        let has_sign = self.pass(&['#']) > 0;
        self.inlines(content)?;
        if !has_sign {
            self.begin_block();
            self.pass(&['=', '-']);
        }
        Ok(())
    }

    /// `first` is the number of the first item, if they have numbers.
    fn list(&mut self, first: Option<usize>, items: &[ListItem], inset: usize) -> Seen {
        let last = first.map_or(0, |first| first + items.len());
        let digits = last.saturating_sub(1).max(1).ilog10() as usize;
        let inset = inset + LIST + digits * DIGIT;
        items.iter().enumerate().try_for_each(|(place, item)| {
            self.begin_block();
            form(match first {
                // "1)" would look like "1.", and a check box stands in the place of the number.
                Some(first) => item.checked.is_none() && self.take(&format!("{}.", first + place)),
                // "+" can stand for something new, and would be the same dot as "-".
                None => self.pass(&['-', '*']) == 1 && self.check_box(item.checked),
            })?;
            self.expect_quote();
            self.blocks(&item.children, inset)
        })
    }

    fn check_box(&mut self, checked: Option<bool>) -> bool {
        let Some(is_checked) = checked else {
            return true;
        };
        self.pass_blanks();
        let begins = self.take("[");
        self.pass_blanks();
        begins && (!is_checked || self.pass(&['x', 'X']) == 1) && self.take("]")
    }

    fn code_block(&mut self, code: &CodeBlock) -> Seen {
        self.pass_blanks();
        let fence = self.next().unwrap_or_default();
        if !matches!(fence, '`' | '~') {
            return self.lines(&code.code);
        }
        form(self.pass(&[fence]) > 2)?;
        let mut words = code.language.iter().chain(&code.meta);
        words.try_for_each(|words| self.words(words))?;
        self.lines(&code.code)?;
        self.begin_block();
        self.pass(&[fence]);
        Ok(())
    }

    fn table(&mut self, table: &Table, inset: usize) -> Seen {
        form(inset + table.head.len() * COLUMN <= ROOM)?;
        self.row(&table.head)?;
        form(self.pass(&['|', ':', '-', ' ', '\t']) > 0)?;
        table.rows.iter().try_for_each(|row| self.row(row))
    }

    fn row(&mut self, cells: &[TableCell]) -> Seen {
        for cell in cells {
            self.pass_borders();
            self.inlines(&cell.content)?;
        }
        self.pass_borders();
        Ok(())
    }

    fn pass_borders(&mut self) {
        self.begin_block();
        while self.pass(&['|']) > 0 {
            self.begin_block();
        }
    }

    fn inlines(&mut self, content: &[Inline]) -> Seen {
        content.iter().try_for_each(|inline| self.inline(inline))
    }

    fn inline(&mut self, inline: &Inline) -> Seen {
        if let Inline::Text { text } = inline {
            return self.words(text);
        }
        self.pass_blanks();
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

    fn words(&mut self, shown: &str) -> Seen {
        // A tab far to the right is drawn as nothing, and the words around it seem to be one.
        form(!shown.contains('\t'))?;
        let mut letters = shown.chars().filter(|letter| *letter != ' ');
        letters.try_for_each(|letter| self.letter(letter))
    }

    fn lines(&mut self, code: &str) -> Seen {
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
        let begin = self.place();
        if letter != '\\' && self.take("\\") {
            self.miss_since(begin, 1);
        }
        sign(self.take(letter.encode_utf8(&mut [0; 4])))
    }

    fn code(&mut self, code: &str) -> Seen {
        let begin = self.place();
        let signs = self.pass(&['`']);
        let is_seen = self.words(code).is_ok() && {
            self.pass_blanks();
            self.pass(&['`']) == signs
        };
        if !is_seen {
            // Within code, a "\" would show, so only the sign in front can have one.
            self.back_to(begin);
        }
        sign(is_seen)
    }

    /// Bold letters show that there were stars, unless these belong to a name such as "**/tmp/**".
    fn bold(&mut self, content: &[Inline]) -> Seen {
        let begin = self.place();
        let is_alone = is_end(self.last(), "([|>");
        sign(self.take("**") || self.take("__"))?;
        let has_stars = self.since(begin) == "**" && self.next() != Some('/');
        self.inlines(content)?;
        let is_bold = has_stars && self.last() != Some('/');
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
        let begin = self.place();
        self.inlines(content)?;
        // Nobody writes the "mailto:" of an address, and few people write "http://".
        form(address.ends_with(self.since(begin)))?;
        form(!is_in_signs || self.take(">"))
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
        while matches!(self.next(), Some(' ' | '\t')) {
            self.pass_blank();
        }
        // Markdown leaves out these blanks, and with them that something belongs to the line above.
        form(self.is_in_column())
    }
}

fn sign(is_seen: bool) -> Seen {
    if is_seen { Ok(()) } else { Err(Lost::Sign) }
}

fn form(is_seen: bool) -> Seen {
    if is_seen { Ok(()) } else { Err(Lost::Form) }
}

/// Whether bold words can end beside this letter.
fn is_end(letter: Option<char>, signs: &str) -> bool {
    letter.is_none_or(|letter| {
        // Chinese and Japanese have no blanks between words.
        letter.is_ascii_whitespace() || !letter.is_ascii() || signs.contains(letter)
    })
}

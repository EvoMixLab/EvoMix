//! Reads a plan next to what Markdown makes of it.

use nsh_base::text_view::{Block, CodeBlock, Document, Inline, ListItem, Table, TableCell};

use super::source::{Added, Source};

/// So wide, in points, is a plan in the smallest window.
const ROOM: usize = 288;
/// A text needs so much of it, and so does a column of a table, half of it for its frame.
const TEXT: usize = 168;
const COLUMN: usize = 48;
/// So far to the right begins what is in a list, and so much further for each digit more of a number.
const LIST: usize = 21;
const DIGIT: usize = 11;
const DIGITS: [char; 10] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];

/// Why people would not see all of a plan.
pub enum Lost {
    /// The next sign is gone. With a "\" in front of it, it would stay.
    Sign,
    /// The next line is a part of the list or the table above it. With an empty line in front of it,
    /// it would not be.
    Line,
    /// Nothing in front of it brings back what is missing, such as room for a table.
    Form,
}

pub type Seen = Result<(), Lost>;

/// Whether people see all of a plan. They know the signs of headings, lists, code, tables, lines and
/// bold words from how these look. Returns what the plan needs to keep others, as far as it has come.
pub fn shows_all(plan: &str, document: &Document) -> Result<(), Vec<Added>> {
    let mut source = Source::new(plan);
    let seen = source.document(document);
    match seen {
        Err(Lost::Sign) => source.miss_next(),
        Err(Lost::Line) => source.part_line(),
        Ok(()) | Err(Lost::Form) => {}
    }
    let added = source.added();
    if seen.is_ok() && added.is_empty() {
        Ok(())
    } else {
        Err(added)
    }
}

/// Each block of the document takes what it comes from.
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
                self.begin()?;
                form(self.pass(&['-', '*', '_', ' ', '\t']) > 2)
            }
            _ => Err(Lost::Form),
        }
    }

    /// Goes to the first sign of something new, which has to stand in its item as words do.
    fn begin(&mut self) -> Seen {
        self.begin_block();
        self.begin_line()
    }

    fn heading(&mut self, content: &[Inline]) -> Seen {
        self.begin()?;
        // Without words there is nothing to see.
        sign(!content.is_empty())?;
        let has_sign = self.pass(&['#']) > 0;
        self.bold_text(content)?;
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
            self.begin()?;
            match first {
                Some(first) => self.number(first + place)?,
                None => self.dot()?,
            }
            let around = self.begin_item();
            self.check_box(item.checked, first.is_some())?;
            self.expect_quote();
            self.blocks(&item.children, inset)?;
            self.end_item(around);
            Ok(())
        })
    }

    /// nsh counts by itself, and draws "1)" as "1.".
    fn number(&mut self, number: usize) -> Seen {
        let begin = self.place();
        self.pass(&DIGITS);
        sign(self.since(begin) == number.to_string() && self.take("."))
    }

    /// All signs would be the same dot, so only the first one is. "+" can stand for something new.
    fn dot(&mut self) -> Seen {
        let next = self.next().filter(|next| matches!(next, '-' | '*'));
        self.dot = self.dot.or(next);
        sign(next.is_some() && next == self.dot)?;
        self.pass(&['-', '*']);
        Ok(())
    }

    fn check_box(&mut self, checked: Option<bool>, has_number: bool) -> Seen {
        let Some(is_checked) = checked else {
            return Ok(());
        };
        self.pass_blanks();
        self.expect_check_box();
        // It would stand in the place of the number.
        sign(!has_number && self.take("["))?;
        self.pass_blanks();
        form((!is_checked || self.pass(&['x', 'X']) == 1) && self.take("]"))
    }

    fn code_block(&mut self, code: &CodeBlock) -> Seen {
        self.begin()?;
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
        self.is_in_table = true;
        let seen = self.rows(table);
        self.is_in_table = false;
        seen
    }

    fn rows(&mut self, table: &Table) -> Seen {
        self.begin()?;
        let has_frame = self.next() == Some('|');
        self.row(&table.head, Self::bold_text)?;
        self.begin_block();
        form(self.pass(&['|', ':', '-', ' ', '\t']) > 0)?;
        table.rows.iter().try_for_each(|cells| {
            self.begin()?;
            let begin = self.place();
            // Markdown takes every line below a table for a row, also one of text.
            let is_row = !has_frame || self.next() == Some('|');
            if is_row && self.row(cells, Self::inlines)? > 0 {
                return Ok(());
            }
            self.back_to(begin);
            Err(Lost::Line)
        })
    }

    /// Returns how many signs stand between the cells and around them.
    fn row(
        &mut self,
        cells: &[TableCell],
        words: fn(&mut Self, &[Inline]) -> Seen,
    ) -> Result<usize, Lost> {
        let mut borders = self.pass_borders();
        for cell in cells {
            words(self, &cell.content)?;
            borders += self.pass_borders();
        }
        Ok(borders)
    }

    fn pass_borders(&mut self) -> usize {
        let mut borders = 0;
        loop {
            self.pass_blanks();
            match self.pass(&['|']) {
                0 => return borders,
                more => borders += more,
            }
        }
    }
}

pub fn sign(is_seen: bool) -> Seen {
    if is_seen { Ok(()) } else { Err(Lost::Sign) }
}

pub fn form(is_seen: bool) -> Seen {
    if is_seen { Ok(()) } else { Err(Lost::Form) }
}

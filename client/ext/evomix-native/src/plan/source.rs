//! Reads the source of a plan next to what Markdown makes of it.

use nsh_base::text_view::{Block, CodeBlock, Document, Inline, ListItem, Table, TableCell};

/// So wide, in points, is a plan in the smallest window.
const ROOM: usize = 288;
/// A text needs so much of it, and so does a column of a table, half of it for its frame.
const TEXT: usize = 168;
const COLUMN: usize = 48;
/// So far to the right begins what is in a list or in a quote, and so much further for each digit
/// more of a number.
const LIST: usize = 21;
const DIGIT: usize = 11;
const QUOTE: usize = 16;
const BLANKS: [char; 4] = [' ', '\t', '\n', '\r'];

/// Whether people see all of a plan: each character, in the same order, or what a mark such as "##"
/// does. Only the address of a link shows once the pointer rests on it.
pub fn shows_all(plan: &str, document: &Document) -> bool {
    let mut source = Source {
        rest: plan,
        last: None,
        is_line_new: true,
    };
    document.footnotes.is_empty() && source.blocks(&document.blocks, 0) && source.is_over()
}

/// What is left of the source. Each part of the document takes what it comes from, and returns false
/// if something else comes next.
struct Source<'a> {
    rest: &'a str,
    /// The character before the rest.
    last: Option<char>,
    /// Nothing but the signs of quotes and lists has come in this line, so that ">" is one, too.
    is_line_new: bool,
}

impl Source<'_> {
    fn blocks(&mut self, blocks: &[Block], inset: usize) -> bool {
        inset + TEXT <= ROOM && blocks.iter().all(|block| self.block(block, inset))
    }

    fn block(&mut self, block: &Block, inset: usize) -> bool {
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
            Block::Blockquote { children, .. } => self.blocks(children, inset + QUOTE),
            Block::CodeBlock(code) => self.code_block(code),
            Block::Table(table) => self.table(table, inset),
            Block::Rule => {
                self.pass_blanks();
                self.pass(&['-', '*', '_', ' ', '\t']) > 2
            }
            _ => false,
        }
    }

    fn heading(&mut self, content: &[Inline]) -> bool {
        self.pass_blanks();
        let has_sign = self.pass(&['#']) > 0;
        let is_shown = self.inlines(content);
        if !has_sign {
            self.pass_blanks();
            self.pass(&['=', '-']);
        }
        is_shown
    }

    /// `first` is the number of the first item, if they have numbers.
    fn list(&mut self, first: Option<usize>, items: &[ListItem], inset: usize) -> bool {
        let last = first.map_or(0, |first| first + items.len());
        let digits = last.saturating_sub(1).max(1).ilog10() as usize;
        let inset = inset + LIST + digits * DIGIT;
        items.iter().enumerate().all(|(place, item)| {
            self.pass_blanks();
            let has_sign = match first {
                Some(first) => {
                    self.take(&(first + place).to_string()) && self.pass(&['.', ')']) == 1
                }
                // "+" can stand for something new, and would be the same dot as "-".
                None => self.pass(&['-', '*']) == 1,
            };
            self.is_line_new = true;
            // A check box shows in the place of a number.
            let is_clear = has_sign && (first.is_none() || item.checked.is_none());
            is_clear && self.check_box(item.checked) && self.blocks(&item.children, inset)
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

    fn code_block(&mut self, code: &CodeBlock) -> bool {
        self.pass_blanks();
        let fence = self.next().unwrap_or_default();
        if !matches!(fence, '`' | '~') {
            return self.text(&code.code);
        }
        let mut words = code.language.iter().chain(&code.meta);
        let is_shown = self.pass(&[fence]) > 2
            && words.all(|words| self.words(words))
            && self.text(&code.code);
        self.pass_blanks();
        self.pass(&[fence]);
        is_shown
    }

    fn table(&mut self, table: &Table, inset: usize) -> bool {
        inset + table.head.len() * COLUMN <= ROOM
            && self.row(&table.head)
            && self.pass(&['|', ':', '-', ' ', '\t']) > 0
            && table.rows.iter().all(|row| self.row(row))
    }

    fn row(&mut self, cells: &[TableCell]) -> bool {
        let is_shown = cells.iter().all(|cell| {
            self.pass_borders();
            self.inlines(&cell.content)
        });
        self.pass_borders();
        is_shown
    }

    fn pass_borders(&mut self) {
        self.pass_blanks();
        while self.pass(&['|']) > 0 {
            self.pass_blanks();
        }
    }

    fn inlines(&mut self, content: &[Inline]) -> bool {
        content.iter().all(|inline| self.inline(inline))
    }

    fn inline(&mut self, inline: &Inline) -> bool {
        match inline {
            Inline::Text { text } => self.words(text),
            Inline::Code { code } => self.code(code),
            Inline::Emphasis { content } => self.stressed("*", content),
            Inline::Strong { content } => self.stressed("**", content),
            Inline::Strikethrough { content } => {
                self.pass_blanks();
                self.take("~~") && self.inlines(content) && self.take("~~")
            }
            Inline::Link {
                url,
                title: None,
                content,
            } => self.link(url, content),
            Inline::Break => true,
            _ => false,
        }
    }

    /// A tab far to the right is drawn as nothing, and the words around it seem to be one.
    fn words(&mut self, shown: &str) -> bool {
        !shown.contains('\t') && self.text(shown)
    }

    fn code(&mut self, code: &str) -> bool {
        self.pass_blanks();
        let signs = self.pass(&['`']);
        let is_shown = signs > 0 && self.words(code);
        self.pass_blanks();
        is_shown && self.pass(&['`']) == signs
    }

    /// Markdown also takes the stars out of "tmp/*.log and cache/*.log", and underscores out of
    /// "__init__.py". So stars count only around whole words, and underscores never.
    fn stressed(&mut self, stars: &str, content: &[Inline]) -> bool {
        self.pass_blanks();
        // Of a single star, people see slanted letters, and macOS has no Chinese ones.
        let has_effect = stars.len() > 1 || plain_text(content).contains(is_slanted);
        has_effect
            && is_apart(self.last, "([\"'|*~>", stars)
            && self.take(stars)
            && is_edge(self.next(), "([\"'`*$#@", stars)
            && self.inlines(content)
            && is_edge(self.last, ")]\"'`*.,:;!?%", stars)
            && self.take(stars)
            && self.is_word_over(stars)
    }

    fn is_word_over(&self, stars: &str) -> bool {
        // A dot can end a sentence, and it can begin the next part of a name.
        let rest = self.rest.trim_start_matches(['.', ',', ':', ';', '!', '?']);
        is_apart(rest.chars().next(), ")]\"'|*~", stars)
    }

    fn link(&mut self, address: &str, content: &[Inline]) -> bool {
        self.pass_blanks();
        if self.take("<") {
            return self.inlines(content) && self.take(">");
        }
        if !self.take("[") {
            return self.inlines(content);
        }
        let words = plain_text(content);
        // Nobody sees a link without words, and words that are an address say where it leads.
        let is_clear =
            words.contains(char::is_alphanumeric) && (!words.contains("://") || words == address);
        let is_shown = is_clear && self.inlines(content);
        self.pass_blanks();
        is_shown && self.take("](") && self.take(address) && self.take(")")
    }

    /// Blanks can be others, because lines of the source do not end where lines on the screen do.
    fn text(&mut self, shown: &str) -> bool {
        let mut letters = shown.chars().filter(|letter| !BLANKS.contains(letter));
        letters.all(|letter| {
            // A line of code can begin with ">", too.
            while !self.rest.starts_with(letter) && self.is_blank() {
                self.step();
            }
            self.rest.starts_with(letter) && self.step()
        })
    }

    fn is_blank(&self) -> bool {
        self.rest.starts_with(BLANKS) || (self.is_line_new && self.rest.starts_with('>'))
    }

    fn pass_blanks(&mut self) {
        while self.is_blank() {
            self.step();
        }
    }

    fn next(&self) -> Option<char> {
        self.rest.chars().next()
    }

    /// Returns how many of these signs have passed.
    fn pass(&mut self, signs: &[char]) -> usize {
        let mut count = 0;
        while self.rest.starts_with(signs) && self.step() {
            count += 1;
        }
        count
    }

    fn take(&mut self, sign: &str) -> bool {
        self.rest.starts_with(sign) && sign.chars().all(|_| self.step())
    }

    /// Returns false at the end.
    fn step(&mut self) -> bool {
        let mut letters = self.rest.chars();
        let Some(letter) = letters.next() else {
            return false;
        };
        self.rest = letters.as_str();
        self.last = Some(letter);
        let is_still_new = self.is_line_new && matches!(letter, ' ' | '\t' | '>');
        self.is_line_new = letter == '\n' || is_still_new;
        true
    }

    fn is_over(&mut self) -> bool {
        self.pass_blanks();
        self.rest.is_empty()
    }
}

fn plain_text(content: &[Inline]) -> String {
    content.iter().map(Inline::plain_text).collect()
}

/// Whether macOS has a slanted one, which is so for Latin, Greek and Cyrillic.
fn is_slanted(letter: char) -> bool {
    letter.is_alphanumeric() && letter < '\u{530}'
}

/// Whether stressed words can stand beside this letter, or at an end of the plan.
fn is_apart(letter: Option<char>, signs: &str, stars: &str) -> bool {
    letter.is_none_or(|letter| {
        // Chinese and Japanese have no blanks between words, and a single star is rare there.
        let is_other = !letter.is_ascii() && (stars.len() > 1 || !letter.is_alphanumeric());
        BLANKS.contains(&letter) || is_other || signs.contains(letter)
    })
}

/// Whether stressed words can begin or end with this letter.
fn is_edge(letter: Option<char>, signs: &str, stars: &str) -> bool {
    letter.is_some_and(|letter| {
        // In paths, two stars always stand beside a "/".
        let is_word = stars.len() > 1 && letter != '/';
        is_word || letter.is_alphanumeric() || !letter.is_ascii() || signs.contains(letter)
    })
}

//! Who writes to the program: people, or a message. What people do while a message goes in waits.

use std::time::Duration;

use evomix_protocol::terminal::Input;
use tokio::time::Instant;

use super::queue::TYPED;
use super::waiting::Waiting;
use super::{InputError, Screen};

/// How long text has to wait before the views say so.
const NOTICE: Duration = Duration::from_millis(500);

/// Says whether a question is over, when it looks at a finished screen.
pub(super) type IsOver = Box<dyn FnMut(&Screen) -> bool + Send>;

#[derive(Default)]
pub(super) struct Keyboard {
    holder: Holder,
    waiting: Waiting,
    /// When the views have to say that text waits.
    notice_at: Option<Instant>,
    /// They say it.
    text_waits: bool,
}

#[derive(Default)]
enum Holder {
    #[default]
    People,
    Message,
    /// A message has it, but it lets people answer a question first.
    Question(IsOver),
}

impl Keyboard {
    /// What people do from now on waits.
    pub(super) fn take(&mut self) {
        self.holder = Holder::Message;
    }

    /// Keys go to the program until the question is over, which it can be already on this screen.
    /// What has waited before goes on waiting.
    pub(super) fn give_way(&mut self, is_over: IsOver, screen: &Screen) {
        self.holder = Holder::Question(is_over);
        self.look(screen);
    }

    pub(super) fn has_given_way(&self) -> bool {
        matches!(self.holder, Holder::Question(_))
    }

    /// Lets keys wait again if the question is over on this screen, and if the screen is finished.
    pub(super) fn look(&mut self, screen: &Screen) {
        if let Holder::Question(is_over) = &mut self.holder
            && screen.redraws_until().is_none()
            && is_over(screen)
        {
            self.take();
        }
    }

    /// Keeps what a person does as long as it has to wait. `false`: it goes to the program.
    pub(super) fn keep(&mut self, input: &Input) -> Result<bool, InputError> {
        if !matches!(self.holder, Holder::Message) {
            return Ok(false);
        }
        if self.waiting.len() + longest(input) > TYPED {
            return Err(InputError::Full);
        }
        self.waiting.add(input);
        if self.waiting.len() == 0 {
            self.notice_at = None;
            self.text_waits = false;
        } else if !self.text_waits {
            self.notice_at.get_or_insert(Instant::now() + NOTICE);
        }
        Ok(true)
    }

    /// Gives the keyboard back to people, and returns what has waited.
    pub(super) fn free(&mut self) -> String {
        std::mem::take(self).waiting.take()
    }

    pub(super) fn has_text(&self) -> bool {
        self.waiting.len() > 0
    }

    pub(super) fn notice_at(&self) -> Option<Instant> {
        self.notice_at
    }

    /// From now on the views say that text waits, if it has waited for long enough.
    pub(super) fn notice(&mut self, now: Instant) {
        self.text_waits |= self.notice_at.take_if(|at| *at <= now).is_some();
    }

    /// Nobody has to hear it while they answer a question, because these keys do not wait.
    pub(super) fn text_waits(&self) -> bool {
        self.text_waits && !self.has_given_way()
    }
}

/// How many bytes this can add to the text that waits.
fn longest(input: &Input) -> usize {
    match input {
        Input::Keys(text) | Input::Paste(text) => text.len(),
        Input::LineBreak => 1,
        Input::Mouse { .. } => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Input {
        Input::Keys(text.to_owned())
    }

    fn screen(output: &str) -> Screen {
        let mut screen = Screen::new(20, 5, 0);
        assert!(screen.read(output.as_bytes()).is_ok());
        screen
    }

    /// Whether the first row of the screen begins with `>`.
    fn has_line(screen: &Screen) -> bool {
        screen.letter(0, 0).is_some_and(|(letter, _)| letter == '>')
    }

    #[test]
    fn keys_wait_only_for_a_message() -> Result<(), InputError> {
        let mut keyboard = Keyboard::default();
        assert!(!keyboard.keep(&keys("a"))?, "the program gets it");
        keyboard.take();
        assert!(keyboard.keep(&keys("b"))?);
        assert!(keyboard.has_text());
        assert!(keyboard.free() == "b");
        assert!(!keyboard.has_text());
        assert!(!keyboard.keep(&keys("c"))?, "the program gets it again");
        Ok(())
    }

    #[test]
    fn keys_pass_while_a_question_is_open() -> Result<(), InputError> {
        let mut keyboard = Keyboard::default();
        keyboard.take();
        assert!(keyboard.keep(&keys("a"))?);
        keyboard.give_way(Box::new(has_line), &screen("a question"));
        assert!(!keyboard.keep(&keys("1"))?, "the answer");
        assert!(keyboard.has_text(), "what was there before goes on waiting");
        keyboard.look(&screen("> "));
        assert!(!keyboard.has_given_way());
        assert!(keyboard.keep(&keys("b"))?);
        keyboard.look(&screen("a question"));
        assert!(keyboard.keep(&keys("c"))?, "only one question");
        keyboard.give_way(Box::new(has_line), &screen("> "));
        assert!(keyboard.keep(&keys("d"))?, "it is over already");
        assert!(keyboard.free() == "abcd");
        Ok(())
    }

    #[test]
    fn a_message_can_take_the_keyboard_back_before_the_question_is_over() -> Result<(), InputError>
    {
        let mut keyboard = Keyboard::default();
        keyboard.take();
        keyboard.give_way(Box::new(has_line), &screen("a question"));
        keyboard.take();
        assert!(keyboard.keep(&keys("a"))?);
        Ok(())
    }

    #[test]
    fn the_views_say_after_half_a_second_that_text_waits() -> Result<(), InputError> {
        let mut keyboard = Keyboard::default();
        keyboard.take();
        assert!(keyboard.notice_at().is_none());
        // An arrow does not wait, so nobody has to know about it.
        keyboard.keep(&keys("\x1b[A"))?;
        assert!(keyboard.notice_at().is_none());

        let before = Instant::now();
        keyboard.keep(&keys("a"))?;
        let first = keyboard.notice_at();
        assert!(first.is_some_and(|at| at >= before + NOTICE && at <= Instant::now() + NOTICE));
        keyboard.keep(&keys("b"))?;
        assert!(keyboard.notice_at() == first, "the first letter counts");
        keyboard.notice(before);
        assert!(!keyboard.text_waits(), "too early");
        keyboard.notice(Instant::now() + NOTICE);
        assert!(keyboard.text_waits());
        assert!(keyboard.notice_at().is_none(), "once is enough");
        keyboard.notice(Instant::now() + NOTICE);
        assert!(keyboard.text_waits(), "a new size has its own time");
        keyboard.keep(&keys("c"))?;
        assert!(keyboard.notice_at().is_none(), "the views say it already");

        keyboard.keep(&keys("\x7f\x7f\x7f"))?;
        assert!(!keyboard.text_waits(), "nothing waits any more");
        keyboard.keep(&keys("d"))?;
        assert!(!keyboard.text_waits() && keyboard.notice_at().is_some());
        keyboard.keep(&keys("\x7f"))?;
        assert!(keyboard.notice_at().is_none(), "it was gone in time");
        keyboard.keep(&keys("e"))?;
        keyboard.notice(Instant::now() + NOTICE);
        keyboard.free();
        assert!(!keyboard.text_waits());

        keyboard.take();
        keyboard.keep(&keys("f"))?;
        keyboard.free();
        assert!(keyboard.notice_at().is_none(), "nothing waits after that");
        Ok(())
    }

    #[test]
    fn at_most_1_mib_waits() -> Result<(), InputError> {
        let mut keyboard = Keyboard::default();
        keyboard.take();
        let half = "x".repeat(1 << 19);
        keyboard.keep(&keys(&half))?;
        keyboard.keep(&Input::Paste(half))?;
        assert!(keyboard.keep(&keys("y")) == Err(InputError::Full));
        assert!(keyboard.keep(&Input::LineBreak) == Err(InputError::Full));
        assert!(keyboard.free().len() == 1 << 20, "nothing has changed");
        Ok(())
    }
}

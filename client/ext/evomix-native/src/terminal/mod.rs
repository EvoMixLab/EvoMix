//! A terminal of the host on a screen of the app. nsh draws it and has the keyboard. What it draws
//! comes from the host, and what somebody types goes there.

mod colors;
mod keys;
mod shell;
mod shown;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use evomix_host::terminal::{InputError, Terminal, View as Window};
use evomix_protocol::terminal::Input;
use nsh_base::{TerminalApi, TerminalEmulatorFactory, TerminalEvent};
use nsh_core::prelude::*;

use crate::background::in_background;
use colors::Palette;
pub use shell::ShellTerminal;
use shown::{Drawn, Shown};

/// What the screen around a terminal may want to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalNews {
    /// What somebody has typed waits for more than half a second, or no longer.
    TextWaits(bool),
    /// Nothing of a text was taken, because too much waits already.
    Full,
}

/// What all parts of the view work with.
#[derive(Clone)]
struct Parts {
    window: Arc<Window>,
    shown: Rc<RefCell<Shown>>,
    /// The terminal of nsh.
    field: ComponentRef<nsh_base::Terminal>,
    tell: Rc<dyn Fn(TerminalNews)>,
}

/// Shows a terminal as long as the component is there that calls this, and only one in each
/// component. It takes the keyboard at once. VoiceOver reads the label for the place where text
/// goes in.
pub fn terminal_view(
    terminal: &Terminal,
    label: SharedString,
    tell: impl Fn(TerminalNews) + 'static,
) -> View {
    let window = Arc::new(terminal.open());
    let parts = Parts {
        shown: Rc::new(RefCell::new(Shown::of(Arc::clone(&window)))),
        window,
        field: component_ref(),
        tell: Rc::new(tell),
    };
    let has_ended = signal(false);
    spawn(parts.clone().follow(has_ended));
    let placed = parts.clone();
    let has_place = Cell::new(false);
    view()
        .flex_1()
        .on_layout(move |_: &Bounds<Points>| {
            // Together with the first picture, so that no key gets lost.
            if !has_place.replace(true) {
                placed.focus();
            }
        })
        .child(parts.lines(label, has_ended))
}

impl Parts {
    fn focus(&self) {
        if let Some(field) = self.field.api::<TerminalApi>() {
            field.focus();
        }
    }

    /// After the end of a program this does nothing.
    fn send(&self, input: Input) {
        if self.window.input(input) == Err(InputError::Full) {
            (self.tell)(TerminalNews::Full);
        }
    }

    /// Shows each newer frame until the view goes away.
    async fn follow(self, has_ended: Signal<bool>) {
        loop {
            let (known, waited) = self.shown.borrow().last();
            let window = Arc::clone(&self.window);
            let newer = in_background(async move { window.after(known).await }).await;
            if newer.text_waits != waited {
                (self.tell)(TerminalNews::TextWaits(newer.text_waits));
            }
            has_ended.set(newer.ended);
            self.shown.borrow_mut().take(newer);
            if let Some(field) = self.field.api::<TerminalApi>() {
                field.write_bytes(b"");
            }
            // So nothing piles up while this Mac is busy.
            next_frame().await;
        }
    }

    /// The terminal of nsh. It gets the lines of the host instead of an emulator.
    fn lines(self, label: SharedString, has_ended: Signal<bool>) -> impl IntoElement {
        let emulator = Drawn {
            shown: Rc::clone(&self.shown),
            palette: computed(Palette::of_the_app),
        };
        provide_context(TerminalEmulatorFactory::new(move |_, _| {
            Box::new(emulator.clone())
        }));
        let window = Arc::clone(&self.window);
        nsh_base::terminal()
            .component_ref(&self.field)
            .accessibility_label(label)
            .font_size(px(12.0))
            .line_height(px(14.0))
            .cursor_blink(false)
            .on_data(move |data: &SharedString| self.send(keys::input(data)))
            .on_resize(move |event: &TerminalEvent| {
                if let &TerminalEvent::Resize(columns, rows) = event {
                    window.resize(columns as u16, rows as u16);
                }
            })
            .test_id("terminal")
            .flex_1()
            .p(px(8.0))
            .opacity(move || if has_ended.get() { 0.5_f32 } else { 1.0 })
    }
}

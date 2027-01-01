//! The mouse in a terminal. nsh selects text and scrolls. While the program wants the mouse, a
//! transparent layer above the text takes it, and while ⌘ is held over a link, one above the link.

use std::cell::Cell as Kept;
use std::rc::{Rc, Weak};

use evomix_protocol::terminal::{Button, Cell};
use nsh_base::{theme, tooltip};
use nsh_core::element::desktop::window_state;
use nsh_core::element::{ResponderEvent, TouchClaim, WheelEvent};
use nsh_core::prelude::*;
use nsh_core::{MouseButton, MouseEvent};

use super::Parts;
use super::links::Address;
use super::mouse::Mouse;
use super::place::{Lines, Place};

pub(super) struct Pointer {
    parts: Parts,
    /// Takes the mouse for the program. This has to be the last node of the view.
    layer: ElementRef,
    lines: Lines,
    mouse: Mouse,
    /// Whether the program wants the mouse.
    is_wanted: Signal<bool>,
    /// Shift keeps the mouse in the app.
    shift: Signal<bool>,
    /// Where the pointer is while ⌘ is held.
    aim: Kept<Option<Point<Points>>>,
    link: Signal<Option<Target>>,
}

/// A link under the pointer, and where its text is.
#[derive(Clone, PartialEq)]
struct Target {
    address: Address,
    bounds: Bounds<Points>,
}

impl Pointer {
    pub fn new(parts: Parts) -> Rc<Self> {
        let pointer = Rc::new_cyclic(|this: &Weak<Self>| {
            let (this, hearing) = (this.clone(), parts.clone());
            let layer = element_ref();
            let lines = Lines::after(layer, move || {
                if let Some(pointer) = this.upgrade() {
                    pointer.look();
                }
            });
            Self {
                parts,
                layer,
                lines,
                mouse: Mouse::new(move |input| hearing.send(input)),
                is_wanted: signal(false),
                shift: signal(false),
                aim: Kept::new(None),
                link: signal(None),
            }
        });
        let away = Rc::clone(&pointer);
        effect(move || {
            // Nobody says when ⌘ goes up in another app.
            if window_state().is_some_and(|window| !window.focused) {
                away.look_away();
            }
        });
        pointer
    }

    /// Hears what the mouse does over this terminal, and puts the layers above it.
    pub fn over(self: &Rc<Self>, terminal: View) -> View {
        let link = self.link;
        let pointer = Rc::clone(self);
        terminal
            // So a press leaves the keyboard where it is.
            .focusable(false)
            .on_mouse_move(heard(self, Self::moved))
            .on_mouse_leave(heard(self, |pointer, _: &MouseEvent| pointer.look_away()))
            .on_mouse_up(heard(self, Self::button_up))
            .on_wheel(heard(self, Self::turned))
            .child(self.layer())
            .child(dynamic(move || {
                link.get().map(|target| pointer.link_layer(target))
            }))
    }

    /// Looks at what the program wants, and at what is under the pointer now.
    pub fn look(&self) {
        let wants = self.parts.shown.borrow().wants();
        self.is_wanted.set(wants.mouse);
        let target = self.aim.get().and_then(|aim| self.target(aim));
        self.link.set(target);
    }

    fn look_away(&self) {
        self.aim.set(None);
        self.link.set(None);
    }

    fn place(&self) -> Option<Place> {
        let count = self.parts.shown.borrow().line_count();
        self.lines.place(count)
    }

    fn target(&self, aim: Point<Points>) -> Option<Target> {
        let place = self.place()?;
        let (line, column) = place.at(aim);
        let (line, column) = (line.try_into().ok()?, column.try_into().ok()?);
        let (link, columns) = self.parts.shown.borrow().link(line, column)?;
        Some(Target {
            address: Address::of(&link)?,
            bounds: place.bounds(line, &columns),
        })
    }

    /// The cell of the screen at this point. Around the screen it is the next one at its edge.
    fn cell(&self, at: Point<Points>) -> Option<Cell> {
        let (line, column) = self.place()?.at(at);
        Some(self.parts.shown.borrow().cell(line, column))
    }

    fn is_for_program(&self) -> bool {
        self.is_wanted.get_untracked() && !self.shift.get_untracked()
    }

    fn moved(&self, event: &MouseEvent) {
        // A layer that comes or goes while a button is down would cut a drag in two.
        if event.pressed_button.is_none() {
            self.shift.set(event.modifiers.shift);
            self.aim.set(event.modifiers.cmd.then_some(event.position));
            self.look();
        }
        if self.is_for_program()
            && !event.modifiers.cmd
            && let Some(at) = self.cell(event.position)
        {
            self.mouse.move_to(at, event.modifiers);
        }
    }

    fn button_up(&self, event: &MouseEvent) {
        let Some(at) = self.cell(event.position) else {
            return;
        };
        // nsh only says when the middle button goes up.
        if event.button == Some(MouseButton::Middle) && self.is_for_program() {
            self.mouse.press(Button::Middle, at, event.modifiers);
        }
        self.mouse.release(at, event.modifiers);
    }

    fn turned(&self, event: &WheelEvent) {
        let wants = self.parts.shown.borrow().wants();
        // Without the mouse, a program on the whole screen gets arrow keys from the host.
        let is_for_program = if wants.mouse {
            !event.modifiers.shift
        } else {
            wants.full_screen
        };
        if is_for_program && let Some(at) = self.cell(event.position) {
            let row_height = self.lines.row_height();
            self.mouse
                .turn(event.delta, row_height, at, event.modifiers);
        }
    }

    fn pressed(&self, event: &ResponderEvent) {
        self.parts.focus();
        // ⌘ is for the app.
        if !event.modifiers.cmd
            && let Some(at) = self.cell(event.location)
        {
            self.mouse.press(Button::Left, at, event.modifiers);
        }
    }

    fn right_pressed(&self, event: &ContextMenuEvent) {
        // Without a pointer somebody asks for a menu with the keyboard.
        if event.pointer_type.is_some()
            && let Some(at) = self.cell(event.position)
        {
            self.parts.focus();
            self.mouse.press(Button::Right, at, event.modifiers);
        }
    }

    fn dragged(&self, event: &ResponderEvent) {
        if !event.modifiers.cmd
            && let Some(at) = self.cell(event.location)
        {
            self.mouse.move_to(at, event.modifiers);
        }
    }

    fn let_go(&self, event: &ResponderEvent) {
        if let Some(at) = self.cell(event.location) {
            self.mouse.release(at, event.modifiers);
        }
    }

    fn layer(self: &Rc<Self>) -> View {
        let (is_wanted, shift) = (self.is_wanted, self.shift);
        view()
            .element_ref(&self.layer)
            .test_id("terminal-mouse")
            .absolute()
            .inset_0()
            .cursor(Cursor::Default)
            .pointer_events(move || {
                if is_wanted.get() && !shift.get() {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .claim_touches(TouchClaim::on_start())
            .on_responder_grant(heard(self, Self::pressed))
            .on_responder_move(heard(self, Self::dragged))
            .on_responder_release(heard(self, Self::let_go))
            .on_responder_terminate(heard(self, Self::let_go))
            .on_context_menu(heard(self, Self::right_pressed))
    }

    /// Opens a link, and says before that where it leads.
    fn link_layer(self: &Rc<Self>, target: Target) -> View {
        let Target { address, bounds } = target;
        let hint = tooltip()
            .open(true)
            .max_w(px(480.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .border(px(1.0))
            .border_color(|| theme().border)
            .bg(|| theme().popover)
            .child(
                text(address.shown())
                    .text_size(px(12.0))
                    .text_color(|| theme().popover_foreground),
            );
        let pointer = Rc::clone(self);
        view()
            .test_id("terminal-link")
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .cursor(Cursor::Pointer)
            .on_press(move |_: &PressEvent| pointer.parts.open(address.as_str()))
            .tooltip(hint)
    }
}

fn heard<E: 'static>(
    pointer: &Rc<Pointer>,
    act: impl Fn(&Pointer, &E) + 'static,
) -> impl Fn(&E) + 'static {
    let pointer = Rc::clone(pointer);
    move |event| act(&pointer, event)
}

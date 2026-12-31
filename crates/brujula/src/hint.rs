// SPDX-License-Identifier: GPL-3.0-or-later
//! The tips of Brújula: what is said about the thing under a resting pointer, drawn by Nodalia UI
//! in a popover of its own that takes neither the pointer nor the keyboard. It comes after a
//! moment, sooner while going from one thing to the next, and goes with the pointer, a press,
//! a key or the wheel.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use brujula_nui::notice::Ruler;
use brujula_nui::tabbar::Tip;
use brujula_nui::tip as view;
use egui::{pos2, Rect};
use nodalia_gtk::gtk::{self, gdk, glib, prelude::*};

use crate::popup::Popup;

/// How long the pointer rests on something before it is said what it is.
const AFTER: Duration = Duration::from_millis(500);
/// The same just after another tip, going along a row of buttons.
const AGAIN: Duration = Duration::from_millis(60);
const STILL_LOOKING: Duration = Duration::from_millis(400);
/// How far a tip sits from what it is about.
const AWAY: i32 = 4;

thread_local! {
    /// When a tip was last left behind by the pointer going on.
    static LEFT: Cell<Option<Instant>> = const { Cell::new(None) };
    static RULER: Ruler = Ruler::new();
}

/// The tip on screen.
struct Shown {
    pop: gtk::Popover,
    /// Draws it: it lives as long as the popover does.
    _popup: Rc<Popup>,
    /// What it is about: while the pointer is here it stays.
    about: Rect,
    /// What listens in the window for the press or the key that takes it away.
    watch: Option<(gtk::Root, gtk::EventControllerLegacy)>,
}

type What = Box<dyn Fn(f32, f32) -> Option<Tip>>;

struct Hint {
    widget: glib::WeakRef<gtk::Widget>,
    /// What there is to say at a point of the widget.
    what: What,
    position: gtk::PositionType,
    at: Cell<(f64, f64)>,
    waiting: RefCell<Option<glib::SourceId>>,
    shown: RefCell<Option<Shown>>,
}

impl Hint {
    fn stop_waiting(&self) {
        if let Some(waiting) = self.waiting.take() {
            waiting.remove();
        }
    }

    fn hide(&self) {
        let Some(shown) = self.shown.take() else {
            return;
        };
        if let Some((window, watch)) = shown.watch {
            window.remove_controller(&watch);
        }
        shown.pop.popdown();
        shown.pop.unparent();
    }

    fn moved(self: &Rc<Self>, x: f64, y: f64, held: bool) {
        // GTK tells the pointer again when something under it is laid out anew.
        if self.at.replace((x, y)) == (x, y) {
            return;
        }
        let gone = self
            .shown
            .borrow()
            .as_ref()
            .map(|shown| !shown.about.contains(pos2(x as f32, y as f32)));
        match gone {
            Some(false) => return,
            Some(true) => {
                self.hide();
                LEFT.set(Some(Instant::now()));
            }
            None => {}
        }
        self.stop_waiting();
        if held {
            return;
        }
        let going_along = LEFT
            .get()
            .is_some_and(|left| left.elapsed() < STILL_LOOKING);
        let wait = if going_along { AGAIN } else { AFTER };
        let this = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(wait, move || {
            if let Some(hint) = this.upgrade() {
                hint.waiting.take();
                hint.show();
            }
        });
        self.waiting.replace(Some(timer));
    }

    fn show(self: &Rc<Self>) {
        let Some(widget) = self.widget.upgrade().filter(|w| w.is_mapped()) else {
            return;
        };
        let (x, y) = self.at.get();
        let Some(tip) = (self.what)(x as f32, y as f32) else {
            return;
        };
        self.hide();
        let look = crate::dialogs::look();
        let size = RULER.with(|ruler| view::size(ruler, &look, &tip.text));
        let text = tip.text;
        let popup = Popup::new(
            look,
            move |ui, look| {
                view::show(ui, look, &text);
                None::<()>
            },
            |(), _| {},
        );
        popup.set_size(size);
        popup.surface.area.set_focusable(false);
        let pop = gtk::Popover::builder()
            .autohide(false)
            .has_arrow(false)
            .can_focus(false)
            .can_target(false)
            .position(self.position)
            .css_classes(["brujula-tip"])
            .child(&popup.surface.root)
            .build();
        // Clear of what it is about, so it never lands under the pointer.
        let (right, down) = match self.position {
            gtk::PositionType::Right => (AWAY, 0),
            _ => (0, AWAY),
        };
        pop.set_offset(right, down);
        pop.set_parent(&widget);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(
            tip.at.left() as i32,
            tip.at.top() as i32,
            tip.at.width() as i32,
            tip.at.height() as i32,
        )));
        let watch = widget.root().map(|window| {
            let watch = gtk::EventControllerLegacy::new();
            watch.set_propagation_phase(gtk::PropagationPhase::Capture);
            let this = Rc::downgrade(self);
            watch.connect_event(move |_, event| {
                use gdk::EventType as E;
                if matches!(
                    event.event_type(),
                    E::ButtonPress | E::KeyPress | E::Scroll | E::TouchBegin
                ) {
                    if let Some(hint) = this.upgrade() {
                        hint.stop_waiting();
                        hint.hide();
                    }
                }
                glib::Propagation::Proceed
            });
            window.add_controller(watch.clone());
            (window, watch)
        });
        pop.popup();
        popup.shown();
        self.shown.replace(Some(Shown {
            pop,
            _popup: popup,
            about: tip.at,
            watch,
        }));
    }
}

fn follow(widget: &gtk::Widget, position: gtk::PositionType, what: What) {
    let hint = Rc::new(Hint {
        widget: widget.downgrade(),
        what,
        position,
        at: Cell::new((-1.0, -1.0)),
        waiting: RefCell::new(None),
        shown: RefCell::new(None),
    });

    let motion = gtk::EventControllerMotion::new();
    motion.set_propagation_phase(gtk::PropagationPhase::Target);
    // A pointer that arrives and stays still says nothing more than that.
    let this = hint.clone();
    motion.connect_enter(move |_, x, y| this.moved(x, y, false));
    let this = hint.clone();
    motion.connect_motion(move |motion, x, y| {
        let buttons = gdk::ModifierType::BUTTON1_MASK
            | gdk::ModifierType::BUTTON2_MASK
            | gdk::ModifierType::BUTTON3_MASK;
        this.moved(x, y, motion.current_event_state().intersects(buttons));
    });
    let this = hint.clone();
    motion.connect_leave(move |_| {
        this.at.set((-1.0, -1.0));
        this.stop_waiting();
        this.hide();
    });
    widget.add_controller(motion);

    // A press before the tip is up: it is not coming.
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let this = hint.clone();
    press.connect_pressed(move |_, _, _, _| this.stop_waiting());
    widget.add_controller(press);

    widget.connect_unmap(move |_| {
        hint.stop_waiting();
        hint.hide();
    });
}

/// Says what `tip` holds beside what it is about, for a view drawn in `area`.
pub fn over(area: &gtk::GLArea, tip: &Rc<RefCell<Option<Tip>>>) {
    let tip = tip.clone();
    follow(
        area.upcast_ref(),
        gtk::PositionType::Bottom,
        Box::new(move |x, y| {
            let tip = tip.borrow();
            tip.as_ref()
                .filter(|tip| tip.at.contains(pos2(x, y)))
                .cloned()
        }),
    );
}

/// Says `text` about all of `widget`, beside the pointer.
pub fn about(widget: &impl IsA<gtk::Widget>, text: &'static str) {
    let weak = widget.as_ref().downgrade();
    follow(
        widget.as_ref(),
        gtk::PositionType::Right,
        Box::new(move |_, y| {
            let widget = weak.upgrade()?;
            Some(Tip {
                text: text.to_owned(),
                at: Rect::from_min_max(pos2(0.0, y - 40.0), pos2(widget.width() as f32, y + 40.0)),
            })
        }),
    );
}

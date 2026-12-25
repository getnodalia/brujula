// SPDX-License-Identifier: GPL-3.0-or-later
//! A Nodalia UI view in a GTK popover, in the bar that drops from the top or in a place of the
//! window: an area of its own, the size of the view, whose graphics memory is given back a while
//! after it goes off screen.

use std::cell::RefCell;
use std::rc::Rc;

use brujula_nui::look::{self, Look};
use brujula_nui::tabbar::Tip;
use nodalia_gtk::gtk::{self, gdk, glib, prelude::*};

use crate::nui::Surface;

/// How long the graphics are kept after the popover closes.
const KEEP: std::time::Duration = std::time::Duration::from_secs(20);

pub struct Popup {
    /// Its `root` is what goes in the popover.
    pub surface: Rc<Surface>,
    look: Rc<RefCell<Look>>,
    /// The graphics memory waiting to be given back.
    release: RefCell<Option<glib::SourceId>>,
}

impl Popup {
    /// `draw` builds each frame and says what the person did; `act` carries it out after the
    /// frame, when the browser is free to change the window.
    pub fn new<O: 'static>(
        look: Look,
        mut draw: impl FnMut(&mut egui::Ui, &Look) -> Option<O> + 'static,
        act: impl Fn(O, &Rc<Surface>) + 'static,
    ) -> Rc<Self> {
        let look = Rc::new(RefCell::new(look));
        let holder: Rc<RefCell<std::rc::Weak<Surface>>> = Rc::default();
        let (used, own, act) = (look.clone(), holder.clone(), Rc::new(act));
        let surface = Surface::new(look::fonts(), move |ui| {
            let look = used.borrow().clone();
            let Some(outcome) = draw(ui, &look) else {
                return;
            };
            let (own, act) = (own.borrow().clone(), act.clone());
            glib::spawn_future_local(async move {
                if let Some(surface) = own.upgrade() {
                    act(outcome, &surface);
                    surface.redraw();
                }
            });
        });
        *holder.borrow_mut() = Rc::downgrade(&surface);
        look.borrow().apply(&surface.context());
        let this = Rc::new(Self {
            surface,
            look,
            release: RefCell::new(None),
        });
        this.on_renewed(|_| {});
        this
    }

    /// Gives a new context the look, and calls `then` to forget what was uploaded to the old.
    pub fn on_renewed(&self, then: impl Fn(&egui::Context) + 'static) {
        let look = self.look.clone();
        self.surface.on_renewed(move |ctx| {
            look.borrow().apply(ctx);
            then(ctx);
        });
    }

    /// For an area that is one more widget of the layout and not in a popover: it follows the
    /// area being mapped and unmapped, and takes only the room it is given.
    pub fn placed(self: &Rc<Self>) {
        let shown = Rc::downgrade(self);
        self.surface.area.connect_map(move |_| {
            if let Some(popup) = shown.upgrade() {
                popup.shown();
            }
        });
        let gone = Rc::downgrade(self);
        self.surface.area.connect_unmap(move |_| {
            if let Some(popup) = gone.upgrade() {
                popup.closed(|| {});
            }
        });
        self.surface.root.set_vexpand(false);
    }

    pub fn set_size(&self, size: egui::Vec2) {
        self.surface
            .root
            .set_size_request(size.x.ceil() as i32, size.y.ceil() as i32);
    }

    pub fn set_look(&self, look: Look) {
        look.apply(&self.surface.context());
        *self.look.borrow_mut() = look;
        self.surface.redraw();
    }

    /// The view is on screen again.
    pub fn shown(&self) {
        if let Some(pending) = self.release.take() {
            pending.remove();
        }
        self.surface.forget();
        self.surface.redraw();
    }

    /// The popover is showing: the keyboard comes here.
    pub fn show(&self) {
        self.shown();
        self.surface.focus();
    }

    /// The view went off screen. After a while the graphics memory is given back, and `then` lets go
    /// of what was read for it.
    pub fn closed(self: &Rc<Self>, then: impl FnOnce() + 'static) {
        let this = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(KEEP, move || {
            let Some(popup) = this.upgrade() else { return };
            popup.release.take();
            if !popup.surface.area.is_mapped() {
                popup.surface.release();
                then();
                crate::memory::give_back();
            }
        });
        if let Some(pending) = self.release.replace(Some(timer)) {
            pending.remove();
        }
    }
}

/// Has GTK show `tip` beside what it is about, and move it when the pointer goes elsewhere.
pub fn hint(area: &gtk::GLArea, tip: &Rc<RefCell<Option<Tip>>>) {
    let tip = tip.clone();
    area.set_has_tooltip(true);
    area.connect_query_tooltip(move |_, _, _, _, tooltip| {
        let tip = tip.borrow();
        let Some(tip) = tip.as_ref() else {
            return false;
        };
        tooltip.set_text(Some(&tip.text));
        tooltip.set_tip_area(&gdk::Rectangle::new(
            tip.at.left() as i32,
            tip.at.top() as i32,
            tip.at.width() as i32,
            tip.at.height() as i32,
        ));
        true
    });
}

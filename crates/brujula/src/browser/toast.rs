//! A notice that rises over the foot of the page, tied to the tab it is about, with buttons.
//! It slides and fades in and out, and goes away on its own when that tab is left. Nodalia UI
//! draws what is in it (`brujula_nui::notice`); GTK paints the card and moves it.

use std::cell::OnceCell;

use brujula_nui::look::Look;
use brujula_nui::notice as view;

use super::*;
use crate::popup::Popup;

/// The widest a notice goes, and what the card's padding and margins take from the page.
const WIDEST: i32 = 640;
const AROUND: i32 = 62;

/// One notice at a time. The page overlay holds `root`.
pub(super) struct Toast {
    pub root: gtk::Revealer,
    card: gtk::Box,
    said: Rc<RefCell<view::Notice>>,
    /// What the buttons do, in their order.
    runs: RefCell<Vec<Box<dyn Fn()>>>,
    look: RefCell<Look>,
    ruler: OnceCell<view::Ruler>,
    /// What draws the notice, once there has been one.
    popup: OnceCell<Rc<Popup>>,
    tab: Cell<Option<TabId>>,
    /// Counts the notices shown, so a timer only closes the one it was set for.
    serial: Cell<u32>,
}

/// A button of a notice: label, whether it is the main one, what it does.
pub(super) type ToastAction = (String, bool, Box<dyn Fn()>);

impl Toast {
    pub(super) fn new() -> Rc<Self> {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("brujula-toast");
        let root = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .transition_duration(240)
            .reveal_child(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .child(&card)
            .build();
        // Nothing of it takes clicks while it is hidden.
        root.set_can_target(false);
        Rc::new(Self {
            root,
            card,
            said: Rc::default(),
            runs: RefCell::new(Vec::new()),
            look: RefCell::new(Look::new(false, "", false)),
            ruler: OnceCell::new(),
            popup: OnceCell::new(),
            tab: Cell::new(None),
            serial: Cell::new(0),
        })
    }

    /// Takes the window's light or dark and the person's accent.
    pub(super) fn set_look(&self, look: Look) {
        if let Some(popup) = self.popup.get() {
            popup.set_look(look.clone());
        }
        *self.look.borrow_mut() = look;
    }

    fn popup(self: &Rc<Self>) -> &Rc<Popup> {
        self.popup.get_or_init(|| {
            let tip = Rc::new(RefCell::new(None));
            let (said, hinted) = (self.said.clone(), tip.clone());
            let weak = Rc::downgrade(self);
            let popup = Popup::new(
                self.look.borrow().clone(),
                move |ui, look| said.borrow().ui(ui, look, &mut hinted.borrow_mut()),
                move |outcome, _| {
                    if let Some(t) = weak.upgrade() {
                        t.answer(outcome);
                    }
                },
            );
            tabbar::hint(&popup.surface.area, &tip);
            popup.placed();
            popup.surface.root.set_hexpand(false);
            self.card.append(&popup.surface.root);
            popup
        })
    }

    fn answer(&self, outcome: view::Outcome) {
        // A notice on its way out takes no more presses.
        if !self.root.reveals_child() {
            return;
        }
        let mut runs = self.runs.take();
        self.hide();
        if let view::Outcome::Action(place) = outcome {
            if place < runs.len() {
                runs.swap_remove(place)();
            }
        }
    }

    /// Shows `text` for the tab `tab`; an earlier notice is replaced.
    pub(super) fn show(
        self: &Rc<Self>,
        tab: Option<TabId>,
        icon: &str,
        text: &str,
        actions: Vec<ToastAction>,
    ) {
        let mut labels = Vec::with_capacity(actions.len());
        let mut runs = Vec::with_capacity(actions.len());
        for (label, main, run) in actions {
            labels.push((label, main));
            runs.push(run);
        }
        let said = view::Notice {
            icon: icon.to_owned(),
            text: text.to_owned(),
            actions: labels,
        };
        let page = self.root.parent().map_or(0, |p| p.width());
        let room = if page > AROUND {
            (page - AROUND).min(WIDEST)
        } else {
            WIDEST
        };
        let size = said.size(
            self.ruler.get_or_init(view::Ruler::new),
            &self.look.borrow(),
            room as f32,
        );
        *self.said.borrow_mut() = said;
        *self.runs.borrow_mut() = runs;
        let popup = self.popup();
        popup.set_size(size);
        popup.surface.forget();
        popup.surface.redraw();
        self.tab.set(tab);
        self.serial.set(self.serial.get().wrapping_add(1));
        self.root.set_can_target(true);
        self.root.set_reveal_child(true);
    }

    /// A short note with no buttons that goes away by itself ("Enlace copiado").
    pub(super) fn flash(self: &Rc<Self>, icon: &str, text: &str) {
        self.show(None, icon, text, Vec::new());
        self.hide_after(std::time::Duration::from_millis(1800));
    }

    /// The notice on screen goes away by itself, unless another one takes its place before.
    pub(super) fn hide_after(self: &Rc<Self>, wait: std::time::Duration) {
        let serial = self.serial.get();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(wait, move || {
            if let Some(t) = weak.upgrade() {
                if t.serial.get() == serial {
                    t.hide();
                }
            }
        });
    }

    pub(super) fn hide(&self) {
        self.serial.set(self.serial.get().wrapping_add(1));
        self.tab.set(None);
        self.root.set_reveal_child(false);
        self.root.set_can_target(false);
    }

    /// Hides the notice when it is about a tab other than `selected`.
    pub(super) fn hide_unless(&self, selected: Option<TabId>) {
        if self.tab.get().is_some() && self.tab.get() != selected {
            self.hide();
        }
    }
}

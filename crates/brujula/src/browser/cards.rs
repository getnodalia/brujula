// SPDX-License-Identifier: GPL-3.0-or-later
//! The pieces of the Peek card, the small window and the tab that floats that Nodalia UI draws
//! (`brujula_nui::card`): an area of GTK for each, whose graphics memory is given back a while
//! after it goes off screen.

use brujula_nui::card as view;

use crate::popup::Popup;

use super::*;

/// The area of `popup` as one more widget of the layout.
fn placed(popup: &Rc<Popup>) {
    let shown = Rc::downgrade(popup);
    popup.surface.area.connect_map(move |_| {
        if let Some(popup) = shown.upgrade() {
            popup.shown();
        }
    });
    let gone = Rc::downgrade(popup);
    popup.surface.area.connect_unmap(move |_| {
        if let Some(popup) = gone.upgrade() {
            popup.closed(|| {});
        }
    });
    popup.surface.root.set_vexpand(false);
}

impl Browser {
    /// The header over a page on its own: its `title`, the button `keep` and the one that closes.
    pub(super) fn card_header(
        self: &Rc<Self>,
        title: Rc<RefCell<String>>,
        keep: &'static str,
        act: impl Fn(&Rc<Self>, view::Outcome) + 'static,
    ) -> Rc<Popup> {
        let tip = Rc::new(RefCell::new(None));
        let hinted = tip.clone();
        let this = Rc::downgrade(self);
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| view::header(ui, look, &title.borrow(), keep, &mut hinted.borrow_mut()),
            move |outcome, _| {
                if let Some(b) = this.upgrade() {
                    act(&b, outcome);
                }
            },
        );
        popup.set_size(egui::vec2(0.0, view::HEIGHT));
        tabbar::hint(&popup.surface.area, &tip);
        placed(&popup);
        popup
    }

    /// The note left where a tab that floats was, with the button that brings it back.
    pub(super) fn float_note(self: &Rc<Self>, id: TabId) -> Rc<Popup> {
        let this = Rc::downgrade(self);
        let popup = Popup::new(
            self.side_list.look(),
            |ui, look| {
                view::note(
                    ui,
                    look,
                    "Esta pestaña está en una ventana flotante.",
                    "Devolverla a esta ventana",
                )
                .then_some(())
            },
            move |(), _| {
                if let Some(b) = this.upgrade() {
                    b.unfloat(id, true);
                }
            },
        );
        popup.set_size(view::NOTE);
        popup.surface.root.set_hexpand(false);
        popup.surface.root.set_halign(gtk::Align::Center);
        placed(&popup);
        popup
    }

    /// Light or dark and the accent, for those that are there.
    pub(super) fn set_card_looks(&self) {
        let look = self.side_list.look();
        if let Some(popup) = self.peek.header.get() {
            popup.set_look(look.clone());
        }
        if let Some(mini) = self.mini.borrow().as_ref() {
            mini.header.set_look(look.clone());
        }
        for floating in self.floats.borrow().values() {
            floating.note.set_look(look.clone());
        }
    }
}

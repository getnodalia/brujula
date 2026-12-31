// SPDX-License-Identifier: GPL-3.0-or-later
//! The loading line along the top of the page, drawn by Nodalia UI (`brujula_nui::progress`). It
//! has graphics memory while something loads and a moment after.

use std::cell::Cell;
use std::rc::Rc;

use brujula_nui::progress as view;
use nodalia_gtk::gtk::{self, prelude::*};

use crate::dialogs;
use crate::popup::Popup;

pub(super) struct Loading {
    popup: Rc<Popup>,
    loaded: Rc<Cell<f32>>,
}

impl Loading {
    pub(super) fn new() -> Self {
        let loaded: Rc<Cell<f32>> = Rc::default();
        let asked = loaded.clone();
        let popup = Popup::new(
            dialogs::look(),
            move |ui, look| {
                view::show(ui, look, asked.get());
                None::<()>
            },
            |(), _| {},
        );
        popup.placed();
        popup.surface.area.set_focusable(false);
        let root = &popup.surface.root;
        root.set_size_request(-1, view::HEIGHT as i32);
        root.set_valign(gtk::Align::Start);
        root.set_can_target(false);
        root.set_visible(false);
        Self { popup, loaded }
    }

    /// What goes over the page.
    pub(super) fn widget(&self) -> &gtk::Overlay {
        &self.popup.surface.root
    }

    /// Shows how much of the page is loaded, or goes away once nothing is loading.
    pub(super) fn set(&self, fraction: Option<f64>) {
        let root = &self.popup.surface.root;
        let Some(fraction) = fraction else {
            root.set_visible(false);
            return;
        };
        self.loaded.set(fraction as f32);
        if root.is_visible() {
            self.popup.surface.redraw();
        } else {
            self.popup.set_look(dialogs::look());
            root.set_visible(true);
        }
    }
}

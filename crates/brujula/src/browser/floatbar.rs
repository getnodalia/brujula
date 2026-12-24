// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar that drops from the top edge of the page. The view is Nodalia UI's
//! (`brujula_nui::floating`); this tells it what the window has and carries out what the person
//! did in it.

use std::cell::OnceCell;

use brujula_nui::floating as view;
use brujula_nui::top;

use super::*;
use crate::popup::Popup;

/// The bar.
pub(super) struct FloatBar {
    /// What the revealer slides down. GTK paints its background and shadow.
    pub root: gtk::Box,
    /// What draws the bar in it, once the browser is there.
    popup: OnceCell<Rc<Popup>>,
}

impl FloatBar {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("brujula-floatbar");
        Self {
            root,
            popup: OnceCell::new(),
        }
    }

    /// Draws again: something it shows has changed.
    pub fn redraw(&self) {
        if let Some(popup) = self.popup.get() {
            popup.surface.redraw();
        }
    }

    /// Takes the window's light or dark and the person's accent.
    pub fn set_look(&self, look: brujula_nui::look::Look) {
        if let Some(popup) = self.popup.get() {
            popup.set_look(look);
        }
    }
}

impl Browser {
    pub(super) fn wire_floatbar(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let acting = this.clone();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| {
                let model = this.upgrade()?.floatbar_model();
                view::ui(ui, look, &model)
            },
            move |outcome, surface| {
                if let Some(b) = acting.upgrade() {
                    b.floatbar_did(outcome, surface);
                }
            },
        );
        // A press on the bar leaves the keyboard where it was.
        popup.surface.area.set_focusable(false);
        popup.surface.root.set_size_request(-1, view::HEIGHT as i32);
        self.floatbar.root.append(&popup.surface.root);
        // The graphics are only kept while the bar is in use.
        let shown = Rc::downgrade(&popup);
        popup.surface.area.connect_map(move |_| {
            if let Some(popup) = shown.upgrade() {
                popup.shown();
            }
        });
        let hidden = Rc::downgrade(&popup);
        popup.surface.area.connect_unmap(move |_| {
            if let Some(popup) = hidden.upgrade() {
                popup.closed(|| {});
            }
        });
        let _ = self.floatbar.popup.set(popup);

        let this = Rc::downgrade(self);
        let redraw = move || {
            if let Some(b) = this.upgrade() {
                b.floatbar.redraw();
            }
        };
        let title = redraw.clone();
        self.window.connect_title_notify(move |_| title());
        let maximized = redraw.clone();
        self.window.connect_maximized_notify(move |_| maximized());
        if let Some(action) = self
            .window
            .lookup_action("toggle-sidebar")
            .and_downcast::<gio::SimpleAction>()
        {
            action.connect_notify_local(None, move |_, _| redraw());
        }
    }

    fn floatbar_model(&self) -> view::Model {
        // The sidebar's page button is the one that is kept up to date; it is never on screen.
        let page = self.chromes.first().and_then(|chrome| {
            let button = &chrome.page_action;
            button.get_visible().then(|| top::Switch {
                // In the accent, so that what the page offers is noticed.
                on: true,
                icon: match button.icon_name().as_deref() {
                    Some("ndl-blocks-symbolic") => "blocks",
                    _ => "window",
                },
                tip: button.tooltip_text().unwrap_or_default().to_string(),
            })
        });
        view::Model {
            title: self.window.title().unwrap_or_default().to_string(),
            sidebar: self
                .window
                .lookup_action("toggle-sidebar")
                .and_then(|a| a.state())
                .and_then(|v| v.get::<bool>())
                .unwrap_or(false),
            page,
            maximized: self.window.is_maximized(),
        }
    }

    fn floatbar_did(self: &Rc<Self>, outcome: view::Outcome, surface: &Rc<crate::nui::Surface>) {
        use view::Outcome;
        match outcome {
            Outcome::ToggleSidebar => self.side_action("win.toggle-sidebar"),
            Outcome::PageAction => self.run_page_action(),
            Outcome::Minimize => self.window.minimize(),
            Outcome::Maximize if self.window.is_maximized() => self.window.unmaximize(),
            Outcome::Maximize => self.window.maximize(),
            Outcome::Close => self.window.close(),
            Outcome::MoveWindow => self.move_window(surface),
            Outcome::TitleDoubleClick => self.title_click("gtk-titlebar-double-click", surface),
            Outcome::TitleMiddleClick => self.title_click("gtk-titlebar-middle-click", surface),
            Outcome::TitleRightClick => self.title_click("gtk-titlebar-right-click", surface),
        }
    }
}

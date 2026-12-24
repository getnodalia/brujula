//! Find in page (Ctrl+F): a small bar at the top right of the page, over it, with the number of
//! matches and the arrows. It is a view of WebKit's `FindController`.

use std::cell::OnceCell;

use brujula_nui::find as view;

use super::*;
use crate::nui::Surface;
use crate::popup::Popup;

use webkit6::FindController;
use webkit6::FindOptions;

/// How many matches are counted at most.
const MAX_MATCHES: u32 = 1000;

pub(super) struct FindBar {
    pub root: gtk::Revealer,
    /// What the revealer slides down. GTK paints its background and shadow.
    panel: gtk::Box,
    /// What the view remembers: the text and how the search went.
    state: Rc<RefCell<view::Find>>,
    /// What draws the bar, once it has been asked for.
    popup: OnceCell<Rc<Popup>>,
    /// The page the bar is searching in, and what listens to it.
    view: RefCell<Option<WebView>>,
    listening: RefCell<Vec<(FindController, glib::SignalHandlerId)>>,
}

impl FindBar {
    pub(super) fn new() -> Rc<Self> {
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("brujula-find");
        let root = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(180)
            .reveal_child(false)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(10)
            .margin_end(14)
            .child(&panel)
            .build();
        root.set_can_target(false);
        Rc::new(Self {
            root,
            panel,
            state: Rc::default(),
            popup: OnceCell::new(),
            view: RefCell::new(None),
            listening: RefCell::new(Vec::new()),
        })
    }

    /// Takes the window's light or dark and the person's accent.
    pub(super) fn set_look(&self, look: brujula_nui::look::Look) {
        if let Some(popup) = self.popup.get() {
            popup.set_look(look);
        }
    }

    fn redraw(&self) {
        if let Some(popup) = self.popup.get() {
            popup.surface.redraw();
        }
    }

    /// Starts searching in `view` and puts the cursor in the box.
    pub(super) fn open(self: &Rc<Self>, view: &WebView) {
        if self.view.borrow().as_ref() != Some(view) {
            self.finish();
            self.attach(view);
        }
        self.state.borrow_mut().open();
        self.root.set_can_target(true);
        self.root.set_reveal_child(true);
        if let Some(popup) = self.popup.get() {
            popup.show();
        }
        if !self.state.borrow().text().is_empty() {
            self.search();
        }
    }

    pub(super) fn close(&self) {
        self.finish();
        self.root.set_reveal_child(false);
        self.root.set_can_target(false);
        if let Some(v) = self.view.borrow_mut().take() {
            v.grab_focus();
        }
    }

    /// Closes the bar when the page in front is not the one it searches in.
    pub(super) fn close_unless(&self, front: Option<&WebView>) {
        let current = self.view.borrow().clone();
        if current.is_some() && current.as_ref() != front {
            self.finish();
            self.root.set_reveal_child(false);
            self.root.set_can_target(false);
            *self.view.borrow_mut() = None;
        }
    }

    fn attach(self: &Rc<Self>, view: &WebView) {
        *self.view.borrow_mut() = Some(view.clone());
        let Some(fc) = view.find_controller() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let failed = fc.connect_failed_to_find_text(move |_| {
            if let Some(b) = weak.upgrade() {
                b.show_count(0);
            }
        });
        let weak = Rc::downgrade(self);
        // `found-text` is not listened to: going to the next match, it counts just that one.
        let counted = fc.connect_counted_matches(move |_, n| {
            if let Some(b) = weak.upgrade() {
                b.show_count(n);
            }
        });
        self.listening
            .borrow_mut()
            .extend([(fc.clone(), failed), (fc, counted)]);
    }

    /// Clears the highlights and lets go of the page's find controller.
    fn finish(&self) {
        for (fc, id) in self.listening.borrow_mut().drain(..) {
            fc.disconnect(id);
        }
        if let Some(fc) = self
            .view
            .borrow()
            .as_ref()
            .and_then(|v| v.find_controller())
        {
            fc.search_finish();
        }
        self.state.borrow_mut().found(None);
        self.redraw();
    }

    fn options() -> u32 {
        (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits()
    }

    fn search(&self) {
        let Some(fc) = self
            .view
            .borrow()
            .as_ref()
            .and_then(|v| v.find_controller())
        else {
            return;
        };
        let text = self.state.borrow().text().to_owned();
        if text.is_empty() {
            fc.search_finish();
            self.state.borrow_mut().found(None);
            self.redraw();
            return;
        }
        fc.search(&text, Self::options(), MAX_MATCHES);
        fc.count_matches(&text, Self::options(), MAX_MATCHES);
    }

    fn step(&self, forward: bool) {
        let Some(fc) = self
            .view
            .borrow()
            .as_ref()
            .and_then(|v| v.find_controller())
        else {
            return;
        };
        let text = self.state.borrow().text().to_owned();
        if text.is_empty() {
            return;
        }
        if forward {
            fc.search_next();
        } else {
            fc.search_previous();
        }
        // The page may have changed since it was counted.
        fc.count_matches(&text, Self::options(), MAX_MATCHES);
    }

    fn show_count(&self, n: u32) {
        {
            let mut state = self.state.borrow_mut();
            let looking = !state.text().is_empty();
            state.found(looking.then_some((n, MAX_MATCHES)));
        }
        self.redraw();
    }
}

impl Browser {
    /// Searches in `view`. What draws the bar is made the first time it is asked for.
    pub(super) fn find_in(self: &Rc<Self>, view: &WebView) {
        if self.find.popup.get().is_none() {
            self.wire_find();
        }
        self.find.open(view);
    }

    fn wire_find(self: &Rc<Self>) {
        let state = self.find.state.clone();
        let this = Rc::downgrade(self);
        let tip: Rc<RefCell<Option<brujula_nui::tabbar::Tip>>> = Rc::default();
        let said = tip.clone();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| {
                let mut state = state.borrow_mut();
                let outcome = state.ui(ui, look);
                *said.borrow_mut() = state.tip().cloned();
                outcome
            },
            move |outcome, surface| {
                if let Some(b) = this.upgrade() {
                    b.find_did(outcome, surface);
                }
            },
        );
        popup.set_size(view::size());
        tabbar::hint(&popup.surface.area, &tip);
        self.find.panel.append(&popup.surface.root);
        // The keyboard comes with the bar, and the graphics are only kept while it is in use.
        let shown = Rc::downgrade(&popup);
        popup.surface.area.connect_map(move |_| {
            if let Some(popup) = shown.upgrade() {
                popup.show();
            }
        });
        let hidden = Rc::downgrade(&popup);
        popup.surface.area.connect_unmap(move |_| {
            if let Some(popup) = hidden.upgrade() {
                popup.closed(|| {});
            }
        });
        let _ = self.find.popup.set(popup);
    }

    fn find_did(self: &Rc<Self>, outcome: view::Outcome, surface: &Rc<Surface>) {
        use view::Outcome;
        match outcome {
            Outcome::Search(_) => self.find.search(),
            Outcome::Next => self.find.step(true),
            Outcome::Previous => self.find.step(false),
            Outcome::Close => self.find.close(),
            Outcome::Menu(at) => {
                let mut menu = menus::Menu::default();
                for (edit, name) in brujula_nui::field::EDITS {
                    let surface = Rc::downgrade(surface);
                    menu.item(
                        name,
                        Box::new(move |_| {
                            if let Some(surface) = surface.upgrade() {
                                surface.edit(edit);
                            }
                        }),
                    );
                }
                self.open_menu_at(menu, &surface.root, at);
            }
        }
    }
}

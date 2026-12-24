// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout with the tabs on top: the bar over the page and the column of essentials beside
//! it. The views are Nodalia UI's (`brujula_nui::tabbar`); this tells them what the browser has
//! and carries out what the person did in them.

use std::cell::OnceCell;

use brujula_nui::look::Look;
use brujula_nui::tabbar as view;

use super::*;
use crate::nui::{Pictures, Surface};
use crate::popup::Popup;

/// The bar is no narrower than what its buttons and a short address take.
const NARROWEST: i32 = 640;

/// The bar and the column.
pub(super) struct TopBar {
    /// Over the page. GTK paints its island.
    pub root: gtk::Box,
    /// Left of the page. GTK paints its island too.
    pub rail: gtk::Box,
    view: Rc<RefCell<view::TabBar>>,
    rail_view: Rc<RefCell<view::Rail>>,
    /// What draws each of the two, once the browser is there.
    popups: OnceCell<[Rc<Popup>; 2]>,
    /// What GTK is to say over each of them.
    tips: [Rc<RefCell<Option<view::Tip>>>; 2],
}

impl TopBar {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("brujula-topbar");
        root.set_visible(false);
        let rail = gtk::Box::new(gtk::Orientation::Vertical, 0);
        rail.add_css_class("brujula-rail");
        rail.set_valign(gtk::Align::Start);
        rail.set_visible(false);
        Self {
            root,
            rail,
            view: Rc::default(),
            rail_view: Rc::default(),
            popups: OnceCell::new(),
            tips: Default::default(),
        }
    }

    /// Takes the light or dark of what they sit on and the person's accent.
    pub fn set_look(&self, look: &Look) {
        for popup in self.popups.get().into_iter().flatten() {
            popup.set_look(look.clone());
        }
    }

    /// Takes what there is to say over the bar (0) or the column (1).
    fn tell(&self, which: usize, tip: Option<&view::Tip>) {
        if self.tips[which].borrow().as_ref() == tip {
            return;
        }
        *self.tips[which].borrow_mut() = tip.cloned();
        if let Some(popups) = self.popups.get() {
            popups[which].surface.area.trigger_tooltip_query();
        }
    }

    /// Makes room for `essentials` tiles in the column.
    pub fn size_rail(&self, essentials: usize) {
        if let Some([_, rail]) = self.popups.get() {
            rail.set_size(view::rail_size(essentials));
        }
    }

    /// Where a popover of the library opens: what holds the bar, and the button in it.
    pub fn library_anchor(&self) -> Option<(gtk::Overlay, egui::Rect)> {
        self.anchor(self.view.borrow().library_rect())
    }

    /// The same for the list of downloads.
    pub fn downloads_anchor(&self) -> Option<(gtk::Overlay, egui::Rect)> {
        self.anchor(self.view.borrow().downloads_rect())
    }

    /// `None` while the bar is away, or before it has been drawn.
    fn anchor(&self, button: Option<egui::Rect>) -> Option<(gtk::Overlay, egui::Rect)> {
        let [bar, _] = self.popups.get()?;
        let root = &bar.surface.root;
        root.is_mapped().then(|| Some((root.clone(), button?)))?
    }
}

/// Has GTK show `tip` beside what it is about, and move it when the pointer goes elsewhere.
pub(super) fn hint(area: &gtk::GLArea, tip: &Rc<RefCell<Option<view::Tip>>>) {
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

/// An area of the layout: as big as it is asked to be, with its graphics kept only while it is
/// on screen.
pub(super) fn place(popup: &Rc<Popup>, into: &gtk::Box) {
    popup.surface.area.set_hexpand(false);
    popup.surface.area.set_vexpand(false);
    into.append(&popup.surface.root);
    let shown = Rc::downgrade(popup);
    popup.surface.area.connect_map(move |_| {
        if let Some(popup) = shown.upgrade() {
            popup.shown();
        }
    });
    let hidden = Rc::downgrade(popup);
    popup.surface.area.connect_unmap(move |_| {
        if let Some(popup) = hidden.upgrade() {
            popup.closed(|| {});
        }
    });
}

impl Browser {
    pub(super) fn wire_tabbar(self: &Rc<Self>) {
        let bar = self.tabbar_popup();
        let rail = self.rail_popup();
        place(&bar, &self.tabbar.root);
        bar.surface.area.set_hexpand(true);
        bar.surface
            .root
            .set_size_request(NARROWEST, view::HEIGHT as i32);
        place(&rail, &self.tabbar.rail);
        hint(&bar.surface.area, &self.tabbar.tips[0]);
        hint(&rail.surface.area, &self.tabbar.tips[1]);
        self.side_list.redraw_with(&bar.surface);
        self.side_list.redraw_with(&rail.surface);
        let _ = self.tabbar.popups.set([bar, rail]);
        let this = Rc::downgrade(self);
        self.window.connect_maximized_notify(move |_| {
            if let Some(b) = this.upgrade() {
                b.side_list.redraw();
            }
        });
    }

    fn tabbar_popup(self: &Rc<Self>) -> Rc<Popup> {
        let pictures: Rc<RefCell<Pictures>> = Rc::default();
        let drawn = pictures.clone();
        let this = Rc::downgrade(self);
        let acting = this.clone();
        let shown = self.tabbar.view.clone();
        let popup = Popup::new(
            self.side_list.drawn_look(),
            move |ui, look| {
                let browser = this.upgrade()?;
                let ctx = ui.ctx().clone();
                let mut pictures = drawn.borrow_mut();
                let model = browser.tabbar_model(&mut |t| pictures.get(&ctx, t))?;
                pictures.sweep();
                let mut view = shown.borrow_mut();
                let outcome = view.ui(ui, look, &model);
                browser.tabbar.tell(0, view.tip());
                outcome
            },
            move |outcome, surface| {
                if let Some(b) = acting.upgrade() {
                    b.tabbar_did(outcome, surface);
                }
            },
        );
        popup.on_renewed(move |_| pictures.borrow_mut().clear());
        popup
    }

    fn rail_popup(self: &Rc<Self>) -> Rc<Popup> {
        let pictures: Rc<RefCell<Pictures>> = Rc::default();
        let drawn = pictures.clone();
        let this = Rc::downgrade(self);
        let acting = this.clone();
        let shown = self.tabbar.rail_view.clone();
        let popup = Popup::new(
            self.side_list.drawn_look(),
            move |ui, look| {
                let browser = this.upgrade()?;
                let ctx = ui.ctx().clone();
                let mut pictures = drawn.borrow_mut();
                let list = browser
                    .side_list
                    .essentials(&browser, &mut |t| pictures.get(&ctx, t))?;
                pictures.sweep();
                let mut view = shown.borrow_mut();
                let outcome = view.ui(ui, look, &list);
                browser.tabbar.tell(1, view.tip());
                outcome
            },
            move |outcome, surface| {
                if let Some(b) = acting.upgrade() {
                    b.side_did(outcome, surface);
                }
            },
        );
        popup.on_renewed(move |_| pictures.borrow_mut().clear());
        popup
    }

    fn tabbar_model(
        &self,
        shown: &mut dyn FnMut(gdk::Texture) -> egui::TextureHandle,
    ) -> Option<view::Model> {
        // In the middle of a change: the change asks for another frame when it is done.
        let tabs = self.model.try_borrow().ok()?;
        let views = self.views.try_borrow().ok()?;
        let current = tabs.selected();
        let pair = self.split_pair();
        let chips = tabs
            .in_space(tabs.current_space())
            .map(|t| side::tab_of(self, &views, t, current, pair, 0, shown))
            .collect();
        Some(view::Model {
            top: self.side_top(),
            tabs: chips,
            assistant: self
                .window
                .lookup_action("toggle-assistant")
                .is_some_and(|a| a.is_enabled()),
            maximized: self.window.is_maximized(),
        })
    }

    fn tabbar_did(self: &Rc<Self>, outcome: view::Outcome, surface: &Rc<Surface>) {
        use view::Outcome;
        match outcome {
            Outcome::Do(outcome) => self.side_did(outcome, surface),
            Outcome::Library(_) => self.toggle_library_popover(),
            Outcome::Minimize => self.window.minimize(),
            Outcome::Maximize if self.window.is_maximized() => self.window.unmaximize(),
            Outcome::Maximize => self.window.maximize(),
            Outcome::CloseWindow => self.window.close(),
        }
    }
}

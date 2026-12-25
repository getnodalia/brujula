// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus. The view is Nodalia UI's (`brujula_nui::menu`), in a GTK popover that puts it
//! where it was asked for; this holds what each row does.

use brujula_nui::menu as view;

use crate::popup::Popup;

use super::*;

/// A menu being put together: its rows and what each of them does.
#[derive(Default)]
pub(super) struct Menu {
    entries: Vec<view::Entry>,
    run: Vec<Handler>,
}

impl Menu {
    fn push(
        &mut self,
        label: &str,
        shortcut: String,
        enabled: bool,
        checked: Option<bool>,
        run: Handler,
    ) {
        self.entries.push(view::Entry::Item(view::Item {
            label: label.to_owned(),
            shortcut,
            enabled,
            checked,
            key: self.run.len(),
        }));
        self.run.push(run);
    }

    pub(super) fn item(&mut self, label: &str, run: Handler) {
        self.push(label, String::new(), true, None, run);
    }

    /// A row that may be greyed out, or ticked.
    pub(super) fn choice(
        &mut self,
        label: &str,
        enabled: bool,
        checked: Option<bool>,
        run: Handler,
    ) {
        self.push(label, String::new(), enabled, checked, run);
    }

    /// What `fill` puts in, apart from what is above it; no line if it puts in nothing.
    pub(super) fn group(&mut self, fill: impl FnOnce(&mut Self)) {
        let above = self.entries.len();
        if above > 0 {
            self.rule();
        }
        let start = self.entries.len();
        fill(self);
        if self.entries.len() == start {
            self.entries.truncate(above);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub(super) fn entries(&self) -> &[view::Entry] {
        &self.entries
    }

    /// A row for an action of the window or of the application, with its keys, greyed out when
    /// the action is off and ticked while what it turns on is on.
    pub(super) fn action(
        &mut self,
        window: &ndl::ApplicationWindow,
        label: &str,
        name: &'static str,
    ) {
        let app = window.application();
        let action = match name.split_once('.') {
            Some(("win", short)) => window.lookup_action(short),
            Some(("app", short)) => app.as_ref().and_then(|a| a.lookup_action(short)),
            _ => None,
        };
        let enabled = action.as_ref().is_none_or(|a| a.is_enabled());
        let checked = action
            .and_then(|a| a.state())
            .and_then(|state| state.get::<bool>());
        let shortcut = app
            .and_then(|a| a.accels_for_action(name).into_iter().next())
            .and_then(|keys| gtk::accelerator_parse(keys.as_str()))
            .map(|(key, mods)| gtk::accelerator_get_label(key, mods).to_string())
            .unwrap_or_default();
        self.push(
            label,
            shortcut,
            enabled,
            checked,
            Box::new(move |b| {
                let _ = gtk::prelude::WidgetExt::activate_action(&b.window, name, None);
            }),
        );
    }

    /// A line between two groups.
    pub(super) fn rule(&mut self) {
        self.entries.push(view::Entry::Rule);
    }

    /// The rows written in `lines` (see `MAIN_MENU`), up to the end of them or of a submenu.
    pub(super) fn fill(
        &mut self,
        window: &ndl::ApplicationWindow,
        lines: &mut dyn Iterator<Item = &'static str>,
    ) {
        while let Some(line) = lines.next() {
            match line {
                "-" => self.rule(),
                "<" => return,
                _ => {
                    if let Some(title) = line.strip_prefix("> ") {
                        self.submenu(title, |menu| menu.fill(window, lines));
                    } else if let Some((label, action)) = line.split_once('=') {
                        self.action(window, label, action);
                    }
                }
            }
        }
    }

    /// A submenu with what `fill` puts in it.
    pub(super) fn submenu(&mut self, label: &str, fill: impl FnOnce(&mut Self)) {
        let outer = std::mem::take(&mut self.entries);
        fill(self);
        let entries = std::mem::replace(&mut self.entries, outer);
        self.entries.push(view::Entry::Submenu {
            label: label.to_owned(),
            entries,
        });
    }
}

impl Browser {
    /// The popover of `menu`, not yet on screen.
    fn menu_popover(self: &Rc<Self>, menu: Menu) -> gtk::Popover {
        let Menu { entries, run } = menu;
        let view = Rc::new(RefCell::new(view::Menu::new(entries)));
        let size = view.borrow().size();
        let pop = gtk::Popover::new();
        let this = Rc::downgrade(self);
        let close = pop.downgrade();
        let drawn = view.clone();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| drawn.borrow_mut().ui(ui, look),
            move |outcome, surface| {
                let Some(pop) = close.upgrade() else { return };
                match outcome {
                    view::Outcome::Resized => {
                        let size = view.borrow().size();
                        surface
                            .root
                            .set_size_request(size.x.ceil() as i32, size.y.ceil() as i32);
                        // A popover of a point is not laid out again by what it hangs from.
                        pop.present();
                    }
                    view::Outcome::Choose(key) => {
                        pop.popdown();
                        if let (Some(b), Some(run)) = (this.upgrade(), run.get(key)) {
                            run(&b);
                        }
                    }
                    view::Outcome::Close => pop.popdown(),
                }
            },
        );
        popup.set_size(size);
        pop.set_child(Some(&popup.surface.root));
        pop.connect_map(move |_| popup.show());
        pop.connect_closed(|_| {
            // Once the popover and its graphics are gone, their memory goes back too.
            glib::timeout_add_local_once(std::time::Duration::from_secs(2), || {
                crate::memory::give_back();
            });
        });
        pop
    }

    /// A menu under the drawn button at `button` of `root`.
    pub(super) fn open_menu_under(
        self: &Rc<Self>,
        menu: Menu,
        root: &gtk::Overlay,
        button: egui::Rect,
    ) {
        side::open_under(root, &self.menu_popover(menu), button);
    }

    /// A menu at the point of `over` the person pressed.
    pub(super) fn open_menu_at(
        self: &Rc<Self>,
        menu: Menu,
        over: &impl IsA<gtk::Widget>,
        at: egui::Pos2,
    ) {
        self.open_menu_from(menu, over, at, gtk::Align::Fill);
    }

    /// The same, `align` saying which side of the menu goes at the point: `Fill` has it under
    /// its middle, `Start` at its left edge.
    pub(super) fn open_menu_from(
        self: &Rc<Self>,
        menu: Menu,
        over: &impl IsA<gtk::Widget>,
        at: egui::Pos2,
        align: gtk::Align,
    ) {
        let pop = self.menu_popover(menu);
        pop.set_halign(align);
        pop.set_parent(over);
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(at.x as i32, at.y as i32, 1, 1)));
        let had_keyboard = over.root().and_then(|root| root.focus());
        pop.connect_closed(move |pop| {
            // The keyboard goes back where it was before what was chosen runs: left to itself,
            // GTK sometimes hands it to the page.
            if let Some(widget) = had_keyboard.as_ref().filter(|w| w.is_mapped()) {
                widget.grab_focus();
            }
            // Later: what was chosen in it is still on its way.
            let pop = pop.clone();
            glib::idle_add_local_once(move || pop.unparent());
        });
        pop.popup();
    }
}

#[cfg(test)]
mod tests {
    use super::MAIN_MENU;

    #[test]
    fn every_line_of_the_main_menu_means_something() {
        let mut depth = 0i32;
        for line in MAIN_MENU.lines().map(str::trim).filter(|l| !l.is_empty()) {
            match line {
                "-" => {}
                "<" => depth -= 1,
                _ if line.starts_with("> ") => depth += 1,
                _ => {
                    let (label, action) = line.split_once('=').expect(line);
                    assert!(!label.is_empty());
                    assert!(
                        action.starts_with("win.") || action.starts_with("app."),
                        "{line}"
                    );
                }
            }
            assert!(depth >= 0, "{line}");
        }
        assert_eq!(depth, 0);
    }
}

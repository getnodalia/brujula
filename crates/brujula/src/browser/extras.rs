//! Bookmarks, spaces and the horizontal tab bar of the browser window.

use super::*;

use brujula_nui::space_editor::{self, SpaceEditor};

use crate::popup::Popup;

impl Browser {
    pub(super) fn horizontal(&self) -> bool {
        self.settings.borrow().appearance.tabs == TabPosition::Horizontal
    }

    pub(super) fn save_bookmarks(&self) {
        if self.private {
            return;
        }
        let _ = paths::write_atomic(&paths::bookmarks_file(), &self.bookmarks.borrow().to_json());
    }

    /// Adds the page in front to the bookmarks, or takes it out.
    pub(super) fn toggle_bookmark(&self) {
        let Some(v) = self.current_view() else { return };
        let Some(url) = self.address_of(&v) else {
            return;
        };
        let title = self.title_of(&v);
        self.bookmarks.borrow_mut().toggle(&url, &title);
        self.save_bookmarks();
        self.refresh_bookmark_action();
    }

    /// Keeps the star in step with the page in front.
    pub(super) fn refresh_bookmark_action(&self) {
        let url = self
            .current_view()
            .and_then(|v| self.address_of(&v))
            .unwrap_or_default();
        let marked = self.bookmarks.borrow().contains(&url);
        if let Some(a) = self.window.lookup_action("toggle-bookmark") {
            if let Some(a) = a.downcast_ref::<gio::SimpleAction>() {
                a.set_state(&marked.to_variant());
                a.set_enabled(url.starts_with("https://") || url.starts_with("http://"));
            }
        }
        let tip = if marked {
            "Quitar de marcadores (Ctrl+D)"
        } else {
            "Añadir a marcadores (Ctrl+D)"
        };
        for c in &self.chromes {
            c.star.set_tooltip_text(Some(tip));
        }
    }

    /// Makes the space of tab `id` the one in front, e.g. after picking a tab in the Spotlight.
    pub(super) fn follow_space_of(self: &Rc<Self>, id: TabId) {
        // The page of an essential is in every space: it never takes the person to another one.
        let Some(space) = self
            .model
            .borrow()
            .get(id)
            .filter(|t| t.essential.is_none())
            .map(|t| t.space)
        else {
            return;
        };
        self.last_in_space.borrow_mut().insert(space, id);
        let changed = self.spaces.borrow_mut().set_current(space);
        if changed {
            self.model.borrow_mut().set_current_space(space);
            self.side_list.redraw();
            self.rebuild_spaces();
        }
    }

    pub(super) fn switch_space(self: &Rc<Self>, id: u32) {
        if self.spaces.borrow().current() == id || !self.spaces.borrow().contains(id) {
            return;
        }
        self.spaces.borrow_mut().set_current(id);
        self.model.borrow_mut().set_current_space(id);
        self.side_list.redraw();
        self.rebuild_spaces();
        let target = {
            let m = self.model.borrow();
            self.last_in_space
                .borrow()
                .get(&id)
                .copied()
                .filter(|t| m.get(*t).is_some_and(|x| x.space == id))
                .or_else(|| m.in_space(id).next().map(|t| t.id))
        };
        match target {
            Some(t) => {
                let c = self.model.borrow_mut().select(t);
                self.apply(c);
            }
            None => {
                self.open_tab(newtab::NEWTAB_URI, None, true);
            }
        }
    }

    pub(super) fn move_tab_to_space(self: &Rc<Self>, id: TabId, space: u32) {
        if !self.spaces.borrow().contains(space) {
            return;
        }
        let (from, selected) = {
            let m = self.model.borrow();
            let Some(tab) = m.get(id) else { return };
            (tab.space, m.selected() == Some(id))
        };
        if from == space {
            return;
        }
        if selected {
            // Something else of this space comes to the front, or a blank tab.
            let other = self
                .model
                .borrow()
                .in_space(from)
                .find(|t| t.id != id)
                .map(|t| t.id);
            match other {
                Some(o) => {
                    let c = self.model.borrow_mut().select(o);
                    self.apply(c);
                }
                None => {
                    self.open_tab(newtab::NEWTAB_URI, None, true);
                }
            }
        }
        let c = self.model.borrow_mut().set_space(id, space);
        self.apply(c);
    }

    /// Tints the sidebar with the colour of the space in front. With `sweep` the gradient glides
    /// in, which is what changing space looks like.
    pub(super) fn apply_space_tint(&self, sweep: bool) {
        let color = {
            let s = self.spaces.borrow();
            s.get(s.current())
                .map(|x| x.color.clone())
                .unwrap_or_default()
        };
        let css = brujula_core::spaces::tint_css(&color);
        self.space_tint.load_from_string(&css);
        if css.is_empty() || self.private {
            self.side.remove_css_class("brujula-tinted");
            return;
        }
        self.side.add_css_class("brujula-tinted");
        if sweep {
            self.side.add_css_class("brujula-sweep");
            let side = self.side.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                side.remove_css_class("brujula-sweep");
            });
        }
    }

    pub(super) fn rebuild_spaces(self: &Rc<Self>) {
        self.schedule_save();
        self.apply_space_tint(true);
        self.side_list.redraw();
    }

    /// Adds a space and goes to it.
    pub(super) fn new_space(self: &Rc<Self>) {
        let id = self.spaces.borrow_mut().add("");
        if let Some(id) = id {
            self.switch_space(id);
            // A new space starts with a name and an icon the user probably wants to change.
            self.side_list.edit_space(id);
        }
    }

    /// A change to a space made on the preferences page: `remove`, `name.<id>` or `icon.<id>`.
    pub(super) fn change_space(self: &Rc<Self>, what: &str, value: &str) {
        if what == "remove" {
            if let Ok(id) = value.parse::<u32>() {
                self.delete_space(id);
            }
            return;
        }
        let Some((field, id)) = what.split_once('.') else {
            return;
        };
        let Ok(id) = id.parse::<u32>() else { return };
        let Some(space) = self.spaces.borrow().get(id).cloned() else {
            return;
        };
        match field {
            "name" => self.spaces.borrow_mut().rename(id, value, &space.icon),
            "icon" => self.spaces.borrow_mut().rename(id, &space.name, value),
            "color" => self.spaces.borrow_mut().set_color(id, value),
            _ => return,
        }
        self.rebuild_spaces();
    }

    /// Removes a space; its tabs go to the one before it.
    pub(super) fn delete_space(self: &Rc<Self>, id: u32) {
        let heir = self.spaces.borrow_mut().remove(id);
        let Some(heir) = heir else { return };
        self.last_in_space.borrow_mut().remove(&id);
        let current = self.spaces.borrow().current();
        self.model.borrow_mut().set_current_space(current);
        let changes = self.model.borrow_mut().move_space(id, heir);
        self.apply(changes);
        let this = self.clone();
        glib::idle_add_local_once(move || {
            this.side_list.redraw();
            this.rebuild_spaces();
        });
    }

    /// Rename, pick the icon of, or delete a space.
    pub(super) fn show_space_menu(self: &Rc<Self>, id: u32, button: egui::Rect) {
        let Some(space) = self.spaces.borrow().get(id).cloned() else {
            return;
        };
        let can_delete = self.spaces.borrow().all().len() > 1;
        let editor = RefCell::new(SpaceEditor::new(
            &space.name,
            &space.icon,
            &space.color,
            can_delete,
        ));
        let pop = gtk::Popover::new();
        let this = Rc::downgrade(self);
        let close = pop.downgrade();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| editor.borrow_mut().ui(ui, look),
            move |outcome, surface| {
                if let space_editor::Outcome::Edit(edit) = outcome {
                    surface.edit(edit);
                    return;
                }
                if let Some(pop) = close.upgrade() {
                    pop.popdown();
                }
                let Some(b) = this.upgrade() else { return };
                match outcome {
                    space_editor::Outcome::Save { name, icon, color } => {
                        b.spaces.borrow_mut().rename(id, &name, &icon);
                        b.spaces.borrow_mut().set_color(id, &color);
                        // After the popover has gone: its anchor is about to be replaced.
                        glib::idle_add_local_once(move || b.rebuild_spaces());
                    }
                    space_editor::Outcome::Delete => b.delete_space(id),
                    space_editor::Outcome::Edit(_) | space_editor::Outcome::Close => {}
                }
            },
        );
        popup.set_size(space_editor::size());
        pop.set_child(Some(&popup.surface.root));
        pop.connect_map(move |_| popup.show());
        side::open_under(self.side_list.widget(), &pop, button);
    }

    /// The tabs of the space in front as chips, for the horizontal layout.
    pub(super) fn rebuild_strip(self: &Rc<Self>) {
        let (tabs, selected) = {
            let m = self.model.borrow();
            (
                m.in_space(m.current_space()).cloned().collect::<Vec<_>>(),
                m.selected(),
            )
        };
        // Pages report loading and progress all the time; building the chips again under the
        // pointer would eat clicks that were half made. Only what the chips show decides.
        let key: String = tabs
            .iter()
            .map(|t| {
                let icon = self
                    .views
                    .borrow()
                    .get(&t.id)
                    .and_then(|v| v.favicon())
                    .map_or(0, |tex| tex.as_ptr() as usize);
                format!(
                    "{}|{}|{}|{}|{}|{icon};",
                    t.id.0,
                    t.title,
                    t.url,
                    t.pinned,
                    selected == Some(t.id)
                )
            })
            .collect();
        if *self.strip_key.borrow() == key {
            return;
        }
        *self.strip_key.borrow_mut() = key;
        while let Some(child) = self.strip.first_child() {
            self.strip.remove(&child);
        }
        for tab in tabs {
            let id = tab.id;
            let title = if !tab.title.is_empty() {
                tab.title.clone()
            } else if tab.url == prefs::SETTINGS_URI {
                "Preferencias".to_owned()
            } else if tab.url.is_empty()
                || tab.url == "about:blank"
                || tab.url == newtab::NEWTAB_URI
            {
                "Nueva pestaña".to_owned()
            } else {
                host_of(&tab.url)
            };
            let icon: gtk::Widget = match self.icon_of(id) {
                Some(tex) => favicons::picture(&tex),
                None => {
                    let img = gtk::Image::from_icon_name("ndl-globe-symbolic");
                    img.set_pixel_size(16);
                    img.upcast()
                }
            };
            let label = gtk::Label::builder()
                .label(&title)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(20)
                .xalign(0.0)
                .build();
            let close = gtk::Button::builder()
                .icon_name("ndl-close-symbolic")
                .css_classes(["flat", "circular", "brujula-tab-close"])
                .tooltip_text("Cerrar pestaña")
                .valign(gtk::Align::Center)
                .build();
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            inner.append(&icon);
            if !tab.pinned {
                inner.append(&label);
                inner.append(&close);
            }
            // A box, not a button: a button inside a button never gets its own clicks, so the
            // close button of a chip would select the tab instead of closing it.
            let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            chip.append(&inner);
            chip.set_tooltip_text(Some(&title));
            chip.add_css_class("brujula-chip");
            if selected == Some(id) {
                chip.add_css_class("brujula-chip-current");
                chip.add_css_class("brujula-current");
            }
            let this = Rc::downgrade(self);
            close.connect_clicked(move |_| {
                if let Some(b) = this.upgrade() {
                    b.close_tab(id);
                }
            });
            let click = gtk::GestureClick::builder().button(0).build();
            let this = Rc::downgrade(self);
            let anchor = chip.clone();
            click.connect_pressed(move |g, _, x, y| {
                let Some(b) = this.upgrade() else { return };
                match g.current_button() {
                    gdk::BUTTON_PRIMARY => {
                        let c = b.model.borrow_mut().select(id);
                        b.apply(c);
                    }
                    gdk::BUTTON_MIDDLE => b.close_tab(id),
                    gdk::BUTTON_SECONDARY => b.show_tab_menu(id, &anchor, x, y),
                    _ => {}
                }
            });
            chip.add_controller(click);
            self.strip.append(&chip);
        }
    }
}

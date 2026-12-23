//! Folders in the sidebar: lines between the tabs, folded and unfolded by clicking them, made
//! and edited from a small popover. Smart folders (a rule on the site or the title) take in
//! the tabs that match without anyone moving them.

use brujula_core::folders::{Folder, Rule};

use super::*;

/// What hovering a folder says.
pub(super) fn tip(folder: &Folder) -> String {
    match &folder.rule {
        Rule::Manual => format!("{} (carpeta)", folder.name),
        Rule::Site(s) => format!("{}: recoge las pestañas de «{s}»", folder.name),
        Rule::Text(t) => format!("{}: recoge las pestañas que mencionan «{t}»", folder.name),
    }
}

fn b_folders(b: &Browser) -> std::cell::Ref<'_, Folders> {
    b.folders.borrow()
}

fn kind_index(kind: &str) -> u32 {
    match kind {
        "site" => 1,
        "text" => 2,
        _ => 0,
    }
}

impl Browser {
    /// Draws the folders again and saves them (after a restore, or when one is made, removed
    /// or changed).
    pub(super) fn folders_changed(self: &Rc<Self>) {
        self.side_list.redraw();
        self.schedule_save();
    }

    pub(super) fn toggle_folder(self: &Rc<Self>, id: u32) {
        self.folders.borrow_mut().toggle(id);
        self.folders_changed();
    }

    /// Puts a tab in a folder (`Some(id)`), takes it out of every folder (`Some(NO_FOLDER)`) or
    /// leaves it to the smart folders (`None`).
    pub(super) fn put_tab_in_folder(self: &Rc<Self>, tab: TabId, folder: Option<u32>) {
        let changes = self.model.borrow_mut().set_folder(tab, folder);
        // Showing the tab is what the user wants after moving it.
        if let Some(f) = folder.filter(|f| *f != NO_FOLDER) {
            self.folders.borrow_mut().open_folder(f);
        }
        self.apply(changes);
        self.folders_changed();
    }

    /// A manual folder holding `tab`, for "new folder with this tab".
    pub(super) fn new_folder_with(self: &Rc<Self>, tab: TabId) {
        let Some(space) = self.model.borrow().get(tab).map(|t| t.space) else {
            return;
        };
        let id = self
            .folders
            .borrow_mut()
            .add(space, "Carpeta", Rule::Manual);
        if let Some(id) = id {
            self.folders_changed();
            self.put_tab_in_folder(tab, Some(id));
            self.edit_folder_later(id);
        }
    }

    /// A folder inside another, named by the user right away.
    pub(super) fn new_subfolder(self: &Rc<Self>, parent: u32) {
        let Some(space) = self.folders.borrow().get(parent).map(|f| f.space) else {
            return;
        };
        let id = self
            .folders
            .borrow_mut()
            .add_in(space, "Carpeta", Rule::Manual, parent);
        match id {
            Some(id) => {
                self.folders_changed();
                self.edit_folder_later(id);
            }
            None => dialogs::notice(
                &self.window,
                "No se puede crear",
                "Las carpetas se pueden anidar hasta tres niveles, y hay un máximo de carpetas.",
            ),
        }
    }

    /// Moves a folder into another, or out to the top of its space.
    pub(super) fn nest_folder(self: &Rc<Self>, id: u32, parent: Option<u32>) {
        if self.folders.borrow_mut().set_parent(id, parent) {
            if let Some(p) = parent {
                self.folders.borrow_mut().open_folder(p);
            }
            self.folders_changed();
        }
    }

    /// Opens the editor of a folder once it is on screen.
    fn edit_folder_later(self: &Rc<Self>, id: u32) {
        self.side_list.edit_folder(id);
    }

    pub(super) fn delete_folder(self: &Rc<Self>, id: u32) {
        self.folders.borrow_mut().remove(id);
        // Its tabs stay where they are, out of any folder (a smart rule that is gone no longer
        // holds them; a manual choice of this folder falls back to the rules of others).
        let members: Vec<TabId> = self
            .model
            .borrow()
            .tabs()
            .iter()
            .filter(|t| t.folder == Some(id))
            .map(|t| t.id)
            .collect();
        for t in members {
            self.model.borrow_mut().set_folder(t, None);
        }
        self.folders_changed();
    }

    pub(super) fn show_folder_menu(self: &Rc<Self>, id: u32, x: f64, y: f64) {
        let pop = gtk::Popover::new();
        pop.set_parent(self.side_list.widget());
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let entry = |label: &str, f: Handler| {
            append_popover_entry(self, &pop, &col, label, f);
        };
        entry(
            "Editar carpeta…",
            Box::new(move |b| b.edit_folder_later(id)),
        );
        entry("Nueva subcarpeta", Box::new(move |b| b.new_subfolder(id)));
        // Nesting: into any other folder of the space where it fits, or back out to the top.
        let (targets, nested) = {
            let f = b_folders(self);
            let space = f.get(id).map_or(0, |x| x.space);
            let targets: Vec<(u32, String)> = f
                .in_space(space)
                .filter(|t| {
                    f.get(id).and_then(|me| me.parent) != Some(t.id) && f.can_nest(id, t.id)
                })
                .map(|t| (t.id, folder_path(&f, t.id)))
                .take(8)
                .collect();
            (targets, f.get(id).is_some_and(|x| x.parent.is_some()))
        };
        for (target, path) in targets {
            entry(
                &format!("Meter en la carpeta {path}"),
                Box::new(move |b| b.nest_folder(id, Some(target))),
            );
        }
        if nested {
            entry(
                "Sacar de la carpeta",
                Box::new(move |b| b.nest_folder(id, None)),
            );
        }
        entry(
            "Cerrar las pestañas de la carpeta",
            Box::new(move |b| {
                let ids: Vec<TabId> = {
                    let m = b.model.borrow();
                    let f = b.folders.borrow();
                    m.tabs()
                        .iter()
                        .filter(|t| {
                            f.folder_of(t.folder, t.space, &t.url, &t.title) == Some(id)
                                && !t.pinned
                        })
                        .map(|t| t.id)
                        .collect()
                };
                for t in ids {
                    b.close_tab(t);
                }
            }),
        );
        entry("Eliminar carpeta", Box::new(move |b| b.delete_folder(id)));
        pop.set_child(Some(&col));
        let pop2 = pop.clone();
        pop.connect_closed(move |_| pop2.unparent());
        pop.popup();
    }

    /// The popover that makes a folder (`id` is `None`) or edits one: a name and, optionally, a
    /// rule that turns it into a smart folder. It points at `at`, a place of the sidebar list.
    pub(super) fn show_folder_editor(self: &Rc<Self>, id: Option<u32>, at: Option<egui::Rect>) {
        let current = id.and_then(|i| self.folders.borrow().get(i).cloned());
        let pop = gtk::Popover::new();
        pop.set_parent(self.side_list.widget());
        if let Some(r) = at {
            pop.set_pointing_to(Some(&gdk::Rectangle::new(
                r.min.x as i32,
                r.min.y as i32,
                (r.width() as i32).max(1),
                (r.height() as i32).max(1),
            )));
        }
        let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
        col.set_margin_top(12);
        col.set_margin_bottom(12);
        col.set_margin_start(12);
        col.set_margin_end(12);
        col.set_size_request(260, -1);
        let name = gtk::Entry::builder()
            .text(current.as_ref().map_or("", |f| f.name.as_str()))
            .placeholder_text("Nombre de la carpeta")
            .max_length(24)
            .build();
        let (kind_now, text_now) = current.as_ref().map_or(("manual", ""), |f| f.rule.parts());
        let kind = gtk::DropDown::from_strings(&[
            "Manual: tú pones las pestañas",
            "Inteligente: por sitio",
            "Inteligente: por texto",
        ]);
        kind.set_selected(kind_index(kind_now));
        let rule = gtk::Entry::builder().text(text_now).max_length(60).build();
        let sync_rule = {
            let rule = rule.clone();
            move |dropdown: &gtk::DropDown| {
                let selected = dropdown.selected();
                rule.set_visible(selected != 0);
                rule.set_placeholder_text(Some(if selected == 1 {
                    "github.com"
                } else {
                    "receta, factura…"
                }));
            }
        };
        sync_rule(&kind);
        kind.connect_selected_notify(sync_rule);
        let hint = gtk::Label::builder()
            .label("Una carpeta inteligente recoge sola las pestañas que coinciden.")
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label"])
            .build();
        let save = gtk::Button::builder()
            .label(if id.is_some() { "Guardar" } else { "Crear" })
            .css_classes(["suggested-action"])
            .build();
        col.append(&name);
        col.append(&kind);
        col.append(&rule);
        col.append(&hint);
        col.append(&save);
        pop.set_child(Some(&col));

        let this = Rc::downgrade(self);
        let pop2 = pop.clone();
        let (name2, kind2, rule2) = (name.clone(), kind.clone(), rule.clone());
        save.connect_clicked(move |_| {
            pop2.popdown();
            let Some(b) = this.upgrade() else { return };
            let kind = match kind2.selected() {
                1 => "site",
                2 => "text",
                _ => "manual",
            };
            let rule = Rule::from_form(kind, &rule2.text());
            match id {
                Some(id) => b.folders.borrow_mut().edit(id, &name2.text(), rule),
                None => {
                    let space = b.model.borrow().current_space();
                    b.folders.borrow_mut().add(space, &name2.text(), rule);
                }
            }
            // After the popover has gone: its anchor may be replaced.
            glib::idle_add_local_once(move || b.folders_changed());
        });
        let save2 = save.clone();
        name.connect_activate(move |_| save2.emit_clicked());
        let pop3 = pop.clone();
        pop.connect_closed(move |_| pop3.unparent());
        pop.popup();
        name.grab_focus();
    }
}

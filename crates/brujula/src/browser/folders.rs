//! Folders in the sidebar: lines between the tabs, folded and unfolded by clicking them, made
//! and edited from a small popover. Smart folders (a rule on the site or the title) take in
//! the tabs that match without anyone moving them.

use brujula_core::folders::{Folder, Rule};

use super::*;
use crate::popup::Popup;

use brujula_nui::folder_editor::{self as view, FolderEditor};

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

    pub(super) fn show_folder_menu(self: &Rc<Self>, id: u32, at: egui::Pos2) {
        let mut menu = menus::Menu::default();
        let mut entry = |label: &str, f: Handler| menu.item(label, f);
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
        self.open_menu_at(menu, self.side_list.area(), at);
    }

    /// The popover that makes a folder (`id` is `None`) or edits one: a name and, optionally, a
    /// rule that turns it into a smart folder. It points at `at`, a place of the sidebar list.
    pub(super) fn show_folder_editor(self: &Rc<Self>, id: Option<u32>, at: Option<egui::Rect>) {
        let current = id.and_then(|i| self.folders.borrow().get(i).cloned());
        let (kind, rule) = current.as_ref().map_or(("manual", ""), |f| f.rule.parts());
        let editor = Rc::new(RefCell::new(FolderEditor::new(
            current.as_ref().map_or("", |f| f.name.as_str()),
            kind,
            rule,
            id.is_none(),
        )));
        let size = editor.borrow().size();
        let pop = gtk::Popover::new();
        let this = Rc::downgrade(self);
        let close = pop.downgrade();
        let drawn = editor.clone();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| drawn.borrow_mut().ui(ui, look),
            move |outcome, surface| {
                let Some(pop) = close.upgrade() else { return };
                match outcome {
                    view::Outcome::Edit(edit) => surface.edit(edit),
                    view::Outcome::Resized => {
                        let size = editor.borrow().size();
                        surface
                            .root
                            .set_size_request(size.x.ceil() as i32, size.y.ceil() as i32);
                        pop.present();
                    }
                    view::Outcome::Close => pop.popdown(),
                    view::Outcome::Save { name, kind, rule } => {
                        pop.popdown();
                        if let Some(b) = this.upgrade() {
                            b.save_folder(id, &name, Rule::from_form(kind, &rule));
                        }
                    }
                }
            },
        );
        popup.set_size(size);
        pop.set_child(Some(&popup.surface.root));
        pop.connect_map(move |_| popup.show());
        pop.set_parent(self.side_list.area());
        if let Some(r) = at {
            pop.set_pointing_to(Some(&gdk::Rectangle::new(
                r.min.x as i32,
                r.min.y as i32,
                (r.width() as i32).max(1),
                (r.height() as i32).max(1),
            )));
        }
        pop.connect_closed(|pop| {
            // Later: what was done in it is still on its way.
            let pop = pop.clone();
            glib::idle_add_local_once(move || pop.unparent());
        });
        pop.popup();
    }

    /// Keeps what the editor of a folder says: a new one, or the one with this `id`.
    fn save_folder(self: &Rc<Self>, id: Option<u32>, name: &str, rule: Rule) {
        match id {
            Some(id) => self.folders.borrow_mut().edit(id, name, rule),
            None => {
                let space = self.model.borrow().current_space();
                self.folders.borrow_mut().add(space, name, rule);
            }
        }
        // After the popover has gone: its anchor may be replaced.
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(b) = this.upgrade() {
                b.folders_changed();
            }
        });
    }
}

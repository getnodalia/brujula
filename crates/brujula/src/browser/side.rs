// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of the sidebar. The view is Nodalia UI's (`brujula_nui::sidebar`); this tells it
//! what the browser has each time it draws and carries out what the person did in it.

use std::cell::Cell;

use brujula_nui::look::{self, Look};
use brujula_nui::sidebar as view;
use egui::TextureHandle;
use nodalia_gtk::gtk::gdk_pixbuf::Pixbuf;

use crate::nui::{upload, Surface};

use super::*;

/// The size the app icons of the essentials are drawn at, in points.
const APP_ICON: i32 = 28;

/// What the view and the browser share.
pub(super) struct SideList {
    surface: Rc<Surface>,
    state: Rc<State>,
}

struct State {
    view: RefCell<view::Sidebar>,
    look: RefCell<Look>,
    browser: RefCell<std::rc::Weak<Browser>>,
    /// The pictures already on the graphics card, by the address of the GTK one. The GTK one is
    /// kept so its address cannot be taken by another while it is here.
    pictures: RefCell<HashMap<usize, (gdk::Texture, TextureHandle)>>,
    /// The app icons of the icon theme, by name.
    apps: RefCell<HashMap<&'static str, Option<gdk::Texture>>>,
    /// The history takes the place of the list.
    hide_list: Cell<bool>,
    /// A folder to open the editor of, once it has been drawn.
    edit: Cell<Option<u32>>,
}

impl SideList {
    pub fn new() -> Self {
        let state = Rc::new(State {
            view: RefCell::new(view::Sidebar::new()),
            look: RefCell::new(Look::new(false, "", false)),
            browser: RefCell::new(std::rc::Weak::new()),
            pictures: RefCell::new(HashMap::new()),
            apps: RefCell::new(HashMap::new()),
            hide_list: Cell::new(false),
            edit: Cell::new(None),
        });
        let weak = Rc::downgrade(&state);
        let surface = Surface::new(look::fonts(), move |ui| {
            if let Some(state) = weak.upgrade() {
                state.draw(ui);
            }
        });
        state.look.borrow().apply(&surface.context());
        Self { surface, state }
    }

    /// The widget, for the sidebar's column.
    pub fn widget(&self) -> &gtk::Overlay {
        &self.surface.root
    }

    /// What menus and popovers open from.
    pub fn area(&self) -> &gtk::GLArea {
        &self.surface.area
    }

    pub fn attach(&self, browser: &Rc<Browser>) {
        *self.state.browser.borrow_mut() = Rc::downgrade(browser);
    }

    /// Draws again: something it shows has changed.
    pub fn redraw(&self) {
        self.surface.redraw();
    }

    /// Takes the window's light or dark and the person's accent.
    pub fn set_look(&self, dark: bool, accent: &str) {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        let look = Look::new(dark, accent, still);
        look.apply(&self.surface.context());
        *self.state.look.borrow_mut() = look;
        self.redraw();
    }

    /// Makes way for the history, or comes back. With the list hidden the area is only as tall
    /// as what is above it.
    pub fn hide_list(&self, hide: bool, essentials: usize) {
        self.state.hide_list.set(hide);
        let root = &self.surface.root;
        self.surface.area.set_vexpand(!hide);
        root.set_vexpand(!hide);
        root.set_height_request(if hide {
            view::top_height(essentials).ceil() as i32
        } else {
            -1
        });
        self.redraw();
    }

    /// Opens the editor of a folder as soon as its row is on screen.
    pub fn edit_folder(&self, id: u32) {
        self.state.edit.set(Some(id));
        self.redraw();
    }
}

impl State {
    fn draw(self: &Rc<Self>, ui: &mut egui::Ui) {
        let Some(browser) = self.browser.borrow().upgrade() else {
            return;
        };
        // In the middle of a change: the change asks for another frame when it is done.
        let Some(model) = self.model(ui.ctx(), &browser) else {
            return;
        };
        let look = self.look.borrow().clone();
        let outcome = self.view.borrow_mut().ui(ui, &look, &model);
        let edit = self.edit.take().map(|id| {
            let at = self.view.borrow().folder_rect(id);
            (id, at)
        });
        if outcome.is_none() && edit.is_none() {
            return;
        }
        // Carried out after the frame: the browser is free to change the window.
        let weak = Rc::downgrade(&browser);
        glib::spawn_future_local(async move {
            let Some(browser) = weak.upgrade() else {
                return;
            };
            if let Some(outcome) = outcome {
                browser.side_did(outcome);
            }
            if let Some((id, at)) = edit {
                browser.show_folder_editor(Some(id), at);
            }
        });
    }

    fn model(&self, ctx: &egui::Context, browser: &Browser) -> Option<view::Model> {
        let tabs = browser.model.try_borrow().ok()?;
        let folders = browser.folders.try_borrow().ok()?;
        let views = browser.views.try_borrow().ok()?;
        let essentials = browser.essentials.try_borrow().ok()?;
        let horizontal =
            browser.settings.try_borrow().ok()?.appearance.tabs == TabPosition::Horizontal;
        let mut used = HashMap::new();
        let mut shown = |texture: gdk::Texture| -> TextureHandle {
            let key = texture.as_ptr() as usize;
            let handle = self
                .pictures
                .borrow()
                .get(&key)
                .map(|(_, h)| h.clone())
                .unwrap_or_else(|| upload(ctx, &texture));
            used.insert(key, (texture, handle.clone()));
            handle
        };

        let current = tabs.selected();
        let space = tabs.current_space();
        let pair = browser.split_pair();
        let folder_of =
            |t: &brujula_core::tabs::Tab| folders.folder_of(t.folder, t.space, &t.url, &t.title);
        let listed: Vec<(&brujula_core::tabs::Tab, Option<u32>)> = tabs
            .in_space(space)
            .filter(|t| t.essential.is_none())
            .map(|t| (t, folder_of(t)))
            .collect();
        let mut tab_entry = |t: &brujula_core::tabs::Tab, folder: Option<u32>| {
            let muted = views.get(&t.id).is_some_and(|v| v.is_muted());
            let sound = match (muted, t.audible) {
                (true, _) => view::Sound::Muted,
                (false, true) => view::Sound::Playing,
                (false, false) => view::Sound::None,
            };
            view::Entry::Tab(view::Tab {
                id: t.id.0,
                title: tab_title(t),
                icon: brujula_nui::spotlight::icon_name(own_page_icon(&t.url)).to_owned(),
                favicon: browser.icon_of(t.id).map(&mut shown),
                loading: t.loading,
                current: current == Some(t.id),
                pinned: t.pinned,
                away: browser.can_return_home(t.id),
                sound,
                split: pair.is_some_and(|(a, b)| a == t.id || b == t.id),
                depth: folder.map_or(0, |f| folders.depth(f) + 1),
            })
        };

        // The pinned tabs that are in no folder, then each folder with its tabs under it, then
        // the rest.
        let mut entries = Vec::new();
        for (t, folder) in &listed {
            if t.pinned && folder.is_none() {
                entries.push(tab_entry(t, None));
            }
        }
        for id in folders.ordered() {
            let Some(folder) = folders.get(id) else {
                continue;
            };
            if folder.space != space {
                continue;
            }
            let members: Vec<_> = listed.iter().filter(|(_, f)| *f == Some(id)).collect();
            let visible = folders.shown(id);
            if visible {
                entries.push(view::Entry::Folder(view::Folder {
                    id,
                    name: folder.name.clone(),
                    open: folder.open,
                    smart: folder.rule.is_smart(),
                    count: members.len(),
                    depth: folders.depth(id),
                    tip: folders::tip(folder),
                }));
            }
            for (t, f) in members {
                // Folded away, unless it is the tab in front.
                if (visible && folder.open) || current == Some(t.id) {
                    entries.push(tab_entry(t, *f));
                }
            }
        }
        for (t, folder) in &listed {
            if !t.pinned && folder.is_none() {
                entries.push(tab_entry(t, None));
            }
        }

        let front = current
            .and_then(|id| tabs.get(id))
            .and_then(|t| t.essential);
        let essentials = if horizontal {
            // They are in the column beside the page.
            Vec::new()
        } else {
            essentials
                .items()
                .iter()
                .map(|e| {
                    let app = essentials::theme_icon(e).and_then(|name| self.app_icon(name));
                    let face = if let Some(texture) = app {
                        view::Face::App(shown(texture))
                    } else if let Some(texture) = favicons::lookup(&e.url) {
                        view::Face::Site(shown(texture))
                    } else {
                        view::Face::Letter(
                            e.initial(),
                            egui::Color32::from_hex(e.color()).unwrap_or(egui::Color32::DARK_GRAY),
                        )
                    };
                    view::Essential {
                        id: e.id,
                        name: e.name.clone(),
                        face,
                        current: front == Some(e.id),
                        open: tabs.essential_tab(e.id).is_some(),
                    }
                })
                .collect()
        };
        // What nothing shows any more leaves the graphics card.
        *self.pictures.borrow_mut() = used;
        Some(view::Model {
            essentials,
            entries,
            hide_list: self.hide_list.get(),
            every_row: crate::a11y::screen_reader(),
        })
    }

    /// The icon the icon theme draws for an app, read once.
    fn app_icon(&self, name: &'static str) -> Option<gdk::Texture> {
        self.apps
            .borrow_mut()
            .entry(name)
            .or_insert_with(|| {
                let display = gdk::Display::default()?;
                // Twice the size, so it is sharp on a dense screen.
                let size = APP_ICON * 2;
                let file = gtk::IconTheme::for_display(&display)
                    .lookup_icon(
                        name,
                        &[],
                        size,
                        1,
                        gtk::TextDirection::None,
                        gtk::IconLookupFlags::empty(),
                    )
                    .file()?;
                match file.path() {
                    Some(path) => Pixbuf::from_file_at_size(path, size, size).ok().map(|p| {
                        gdk::MemoryTexture::new(
                            p.width(),
                            p.height(),
                            if p.has_alpha() {
                                gdk::MemoryFormat::R8g8b8a8
                            } else {
                                gdk::MemoryFormat::R8g8b8
                            },
                            &p.read_pixel_bytes(),
                            p.rowstride() as usize,
                        )
                        .upcast()
                    }),
                    None => gdk::Texture::from_file(&file).ok(),
                }
            })
            .clone()
    }
}

/// The title a tab goes by: the page's, or a name for what has none.
pub(super) fn tab_title(tab: &brujula_core::tabs::Tab) -> String {
    if !tab.title.is_empty() {
        tab.title.clone()
    } else if tab.url == prefs::SETTINGS_URI {
        "Preferencias".to_owned()
    } else if tab.url == WELCOME_URI {
        "Bienvenida".to_owned()
    } else if tab.url == NEWS_URI {
        "Novedades".to_owned()
    } else if tab.url.is_empty() || tab.url == "about:blank" || tab.url == newtab::NEWTAB_URI {
        "Nueva pestaña".to_owned()
    } else {
        host_of(&tab.url)
    }
}

/// Where a menu opens: the point the person pressed.
fn spot(at: egui::Pos2) -> (f64, f64) {
    (f64::from(at.x), f64::from(at.y))
}

impl Browser {
    /// Carries out what the person did in the list.
    fn side_did(self: &Rc<Self>, outcome: view::Outcome) {
        use view::Outcome;
        let area = self.side_list.area().clone();
        match outcome {
            Outcome::Select(id) => {
                let changes = self.model.borrow_mut().select(TabId(id));
                self.apply(changes);
                self.focus_page();
            }
            Outcome::Close(id) => {
                self.close_tab(TabId(id));
                self.focus_page();
            }
            Outcome::Mute(id) => {
                self.toggle_mute(TabId(id));
                self.focus_page();
            }
            Outcome::Home(id) => {
                self.return_to_pinned(TabId(id));
                self.focus_page();
            }
            Outcome::TabMenu(id, at) => {
                let (x, y) = spot(at);
                self.show_tab_menu(TabId(id), &area, x, y);
            }
            Outcome::Move { tab, onto, after } => {
                self.drop_tab(TabId(tab), TabId(onto), after);
                self.focus_page();
            }
            Outcome::Fold(id) => {
                self.toggle_folder(id);
                self.focus_page();
            }
            Outcome::FolderMenu(id, at) => {
                let (x, y) = spot(at);
                self.show_folder_menu(id, x, y);
            }
            Outcome::NewTab => {
                // The action, so it does exactly what Ctrl+T does.
                let _ = gtk::prelude::WidgetExt::activate_action(&self.window, "win.new-tab", None);
            }
            Outcome::NewFolder(at) => self.show_folder_editor(None, Some(at)),
            Outcome::OpenEssential(id) => self.open_essential(id),
            Outcome::EssentialMenu(id, at) => {
                let (x, y) = spot(at);
                self.show_essential_menu(id, &area, x, y);
            }
            Outcome::MoveEssential { id, onto, after } => {
                self.essentials.borrow_mut().move_next_to(id, onto, after);
                self.save_essentials();
                self.refresh_essentials();
            }
            Outcome::Leave => self.focus_page(),
        }
        self.side_list.redraw();
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The sidebar. The view is Nodalia UI's (`brujula_nui::sidebar`); this tells it
//! what the browser has each time it draws and carries out what the person did in it.

use std::cell::Cell;
use std::path::Path;

use brujula_nui::bottom;
use brujula_nui::look::{self, Look};
use brujula_nui::sidebar as view;
use brujula_nui::top;
use nodalia_gtk::gtk::gdk_pixbuf::Pixbuf;

use crate::nui::{Pictures, Surface};

use super::*;

/// The size the app icons of the essentials are drawn at, in points.
const APP_ICON: i32 = 28;

/// What the view and the browser share.
pub(super) struct SideList {
    surface: Rc<Surface>,
    state: Rc<State>,
    /// Other areas that show what the sidebar does, drawn again along with it.
    also: RefCell<Vec<Rc<Surface>>>,
}

struct State {
    view: RefCell<view::Sidebar>,
    /// What the sidebar and the tab bar are drawn with: the frame's light or dark, where the
    /// frame has a colour of its own.
    look: RefCell<Look>,
    /// What popovers are drawn with: always the window's.
    window_look: RefCell<Look>,
    browser: RefCell<std::rc::Weak<Browser>>,
    pictures: RefCell<Pictures>,
    /// The app icons of the icon theme, by name.
    apps: RefCell<HashMap<&'static str, Option<gdk::Texture>>>,
    /// A folder to open the editor of, once it has been drawn.
    edit: Cell<Option<u32>>,
    /// The same for a space.
    edit_space: Cell<Option<u32>>,
}

impl SideList {
    pub fn new() -> Self {
        let state = Rc::new(State {
            view: RefCell::new(view::Sidebar::new()),
            look: RefCell::new(Look::new(false, "", false)),
            window_look: RefCell::new(Look::new(false, "", false)),
            browser: RefCell::new(std::rc::Weak::new()),
            pictures: RefCell::new(Pictures::default()),
            apps: RefCell::new(HashMap::new()),
            edit: Cell::new(None),
            edit_space: Cell::new(None),
        });
        let weak = Rc::downgrade(&state);
        let surface = Surface::new(look::fonts(), move |ui| {
            if let Some(state) = weak.upgrade() {
                state.draw(ui);
            }
        });
        state.look.borrow().apply(&surface.context());
        let weak = Rc::downgrade(&state);
        surface.on_renewed(move |ctx| {
            if let Some(state) = weak.upgrade() {
                state.look.borrow().apply(ctx);
                state.pictures.borrow_mut().clear();
            }
        });
        Self {
            surface,
            state,
            also: RefCell::new(Vec::new()),
        }
    }

    /// Draws `surface` again whenever the sidebar is.
    pub fn redraw_with(&self, surface: &Rc<Surface>) {
        self.also.borrow_mut().push(surface.clone());
    }

    /// The essentials as their tiles show them; `shown` puts a picture on the card of the view
    /// that asks. `None` in the middle of a change.
    pub fn essentials(
        &self,
        browser: &Browser,
        shown: &mut dyn FnMut(gdk::Texture) -> egui::TextureHandle,
    ) -> Option<Vec<view::Essential>> {
        let tabs = browser.model.try_borrow().ok()?;
        let list = browser.essentials.try_borrow().ok()?;
        Some(self.state.essentials(&tabs, &list, shown))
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
        for other in self.also.borrow().iter() {
            other.redraw();
        }
    }

    /// Takes the window's light or dark, the frame's where it has a colour of its own, and the
    /// person's accent.
    pub fn set_look(&self, dark: bool, frame: Option<bool>, accent: &str) {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        *self.state.window_look.borrow_mut() = Look::new(dark, accent, still);
        let look = Look::new(frame.unwrap_or(dark), accent, still);
        look.apply(&self.surface.context());
        *self.state.look.borrow_mut() = look;
        self.redraw();
    }

    /// The library takes the place of the list, with `query` in its search and the keyboard.
    pub fn open_library(&self, query: &str) {
        self.state.view.borrow_mut().open_library(query);
        self.surface.forget();
        self.surface.focus();
        self.redraw();
    }

    /// What the sidebar and the tab bar are drawn with now.
    pub fn drawn_look(&self) -> Look {
        self.state.look.borrow().clone()
    }

    /// What popovers and the bar over the page draw with now.
    pub fn look(&self) -> Look {
        self.state.window_look.borrow().clone()
    }

    /// Does what the menu of a field of the sidebar asked for.
    pub fn edit(&self, edit: brujula_nui::field::Edit) {
        self.surface.edit(edit);
    }

    /// Whether the keyboard is here.
    pub fn has_focus(&self) -> bool {
        self.surface.area.has_focus()
    }

    /// Where the button of the downloads is.
    pub fn downloads_button(&self) -> Option<egui::Rect> {
        self.state.view.borrow().downloads_rect()
    }

    /// Opens the editor of a space as soon as its button is on screen.
    pub fn edit_space(&self, id: u32) {
        self.state.edit_space.set(Some(id));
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
        let space = self.edit_space.get().and_then(|id| {
            let at = self.view.borrow().space_rect(id);
            if at.is_none() {
                // Its button has not been drawn yet, or is still out of sight.
                ui.ctx().request_repaint();
            }
            Some((id, at?))
        });
        if space.is_some() {
            self.edit_space.set(None);
        }
        if outcome.is_none() && edit.is_none() && space.is_none() {
            return;
        }
        // Carried out after the frame: the browser is free to change the window.
        let weak = Rc::downgrade(&browser);
        glib::spawn_future_local(async move {
            let Some(browser) = weak.upgrade() else {
                return;
            };
            if let Some(outcome) = outcome {
                browser.side_did(outcome, &browser.side_list.surface);
            }
            if let Some((id, at)) = edit {
                browser.show_folder_editor(Some(id), at);
            }
            if let Some((id, at)) = space {
                browser.show_space_menu(id, at);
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
        let mut pictures = self.pictures.borrow_mut();
        let mut shown = |texture: gdk::Texture| pictures.get(ctx, texture);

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
            let depth = folder.map_or(0, |f| folders.depth(f) + 1);
            view::Entry::Tab(tab_of(browser, &views, t, current, pair, depth, &mut shown))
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

        let essentials = if horizontal {
            // They are in the column beside the page.
            Vec::new()
        } else {
            self.essentials(&tabs, &essentials, &mut shown)
        };
        let every_row = crate::a11y::screen_reader();
        let library = browser
            .hist
            .open_in_sidebar()
            .then(|| browser.hist.model(&mut shown, every_row));
        // What nothing shows any more leaves the graphics card.
        pictures.sweep();
        Some(view::Model {
            top: browser.side_top(),
            bottom: browser.side_bottom()?,
            essentials,
            entries,
            library,
            every_row,
        })
    }

    /// The essentials as their tiles show them.
    fn essentials(
        &self,
        tabs: &brujula_core::tabs::TabModel,
        list: &brujula_core::essentials::Essentials,
        shown: &mut dyn FnMut(gdk::Texture) -> egui::TextureHandle,
    ) -> Vec<view::Essential> {
        let front = tabs
            .selected()
            .and_then(|id| tabs.get(id))
            .and_then(|t| t.essential);
        list.items()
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
                    Some(path) => picture_of(&path, size),
                    None => gdk::Texture::from_file(&file).ok(),
                }
            })
            .clone()
    }
}

/// A tab as its row or its chip shows it, `depth` folders deep.
pub(super) fn tab_of(
    browser: &Browser,
    views: &HashMap<TabId, WebView>,
    tab: &brujula_core::tabs::Tab,
    current: Option<TabId>,
    pair: Option<(TabId, TabId)>,
    depth: usize,
    shown: &mut dyn FnMut(gdk::Texture) -> egui::TextureHandle,
) -> view::Tab {
    let muted = views.get(&tab.id).is_some_and(|v| v.is_muted());
    let sound = match (muted, tab.audible) {
        (true, _) => view::Sound::Muted,
        (false, true) => view::Sound::Playing,
        (false, false) => view::Sound::None,
    };
    view::Tab {
        id: tab.id.0,
        title: tab_title(tab),
        icon: brujula_nui::spotlight::icon_name(own_page_icon(&tab.url)).to_owned(),
        favicon: browser.icon_of(tab.id).map(shown),
        loading: tab.loading,
        current: current == Some(tab.id),
        pinned: tab.pinned,
        away: browser.can_return_home(tab.id),
        sound,
        split: pair.is_some_and(|(a, b)| a == tab.id || b == tab.id),
        depth,
    }
}

/// The picture in the file at `path`, no bigger than `size` pixels either way.
fn picture_of(path: &Path, size: i32) -> Option<gdk::Texture> {
    Pixbuf::from_file_at_size(path, size, size)
        .ok()
        .map(|p| texture_of(&p))
}

/// The pixels of `p` as GTK shows them.
pub(super) fn texture_of(p: &Pixbuf) -> gdk::Texture {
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

/// A popover under a button the sidebar draws. It goes once it closes.
pub(super) fn open_under(root: &gtk::Overlay, pop: &gtk::Popover, button: egui::Rect) {
    // A button nobody sees, over the drawn one. It keeps the popover placed and sized as what is
    // in it changes, which the drawing area does not do for one of its own.
    let anchor = gtk::MenuButton::builder()
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .margin_start(button.left() as i32)
        .margin_top(button.top() as i32)
        .width_request(button.width() as i32)
        .height_request(button.height() as i32)
        .opacity(0.0)
        .can_target(false)
        .focusable(false)
        .popover(pop)
        .build();
    root.add_overlay(&anchor);
    let (root, gone) = (root.clone(), anchor.clone());
    // Once: the popover of the downloads is opened again and again.
    let handler = Rc::new(RefCell::new(None));
    let own = handler.clone();
    *handler.borrow_mut() = Some(pop.connect_closed(move |pop| {
        if let Some(id) = own.take() {
            pop.disconnect(id);
        }
        // Later: what was chosen in it is still on its way.
        let (root, gone) = (root.clone(), gone.clone());
        glib::idle_add_local_once(move || {
            if gone.parent().is_some() {
                gone.set_popover(None::<&gtk::Popover>);
                root.remove_overlay(&gone);
            }
        });
    }));
    // Once it has its place and its style.
    glib::idle_add_local_once(move || anchor.popup());
}

/// Where a menu opens: the point the person pressed.
fn spot(at: egui::Pos2) -> (f64, f64) {
    (f64::from(at.x), f64::from(at.y))
}

impl Browser {
    /// What the top of the sidebar shows: what its buttons hold and what the actions say.
    pub(super) fn side_top(&self) -> top::Top {
        let chrome = &self.chrome;
        let action = |name: &str| self.window.lookup_action(name);
        let enabled = |name: &str| action(name).is_some_and(|a| a.is_enabled());
        let on = |name: &str| {
            action(name)
                .and_then(|a| a.state())
                .and_then(|v| v.get::<bool>())
                .unwrap_or(false)
        };
        let tip = |button: &gtk::Widget| button.tooltip_text().unwrap_or_default().to_string();
        let switch = |button: &gtk::Widget, icon: &'static str, on: bool| {
            button.get_visible().then(|| top::Switch {
                on,
                icon,
                tip: tip(button),
            })
        };
        let mark = match chrome.url_icon.icon_name().as_deref() {
            Some("ndl-unlock-symbolic") => top::Mark::Unsafe,
            Some("ndl-lock-symbolic") => top::Mark::Safe,
            _ => top::Mark::Search,
        };
        let page_icon = match chrome.page_action.icon_name().as_deref() {
            Some("ndl-blocks-symbolic") => "blocks",
            _ => "window",
        };
        top::Top {
            back: enabled("back"),
            forward: enabled("forward"),
            loading: chrome.reload.icon_name().as_deref() == Some("ndl-stop-symbolic"),
            address: chrome.url_label.label().to_string(),
            mark,
            sidebar: on("toggle-sidebar"),
            extensions: chrome.ext.get_visible(),
            // In the accent, so that what the page offers is noticed.
            page: switch(chrome.page_action.upcast_ref(), page_icon, true),
            shield: switch(
                chrome.shield.upcast_ref(),
                "shield-check",
                on("toggle-site-adblock"),
            ),
            star: switch(chrome.star.upcast_ref(), "star", on("toggle-bookmark")),
        }
    }

    /// What the bottom of the sidebar shows.
    fn side_bottom(&self) -> Option<bottom::Bottom> {
        let spaces = self.spaces.try_borrow().ok()?;
        let current = spaces.current();
        Some(bottom::Bottom {
            spaces: spaces
                .all()
                .iter()
                .map(|s| bottom::Space {
                    id: s.id,
                    name: s.name.clone(),
                    icon: s.icon.clone(),
                    current: s.id == current,
                })
                .collect(),
            private: self.private,
            assistant: self
                .window
                .lookup_action("toggle-assistant")
                .is_some_and(|a| a.is_enabled()),
            library: self.hist.open_in_sidebar(),
        })
    }

    /// The list of downloads, under its button.
    pub(super) fn show_downloads(&self) {
        let pop = &self.dl.popover;
        let anchor = if self.horizontal() {
            self.tabbar.downloads_anchor()
        } else {
            let root = self.side_list.widget();
            // Not while the sidebar is away.
            root.is_mapped()
                .then(|| self.side_list.downloads_button())
                .flatten()
                .map(|button| (root.clone(), button))
        };
        // Already open.
        if let (Some((root, button)), None) = (anchor, pop.parent()) {
            open_under(&root, pop, button);
        }
    }

    /// Draws the sidebar again when something its top shows changes.
    pub(super) fn watch_side_top(self: &Rc<Self>) {
        let chrome = &self.chrome;
        let widgets: [&gtk::Widget; 7] = [
            chrome.url_label.upcast_ref(),
            chrome.url_icon.upcast_ref(),
            chrome.reload.upcast_ref(),
            chrome.ext.upcast_ref(),
            chrome.shield.upcast_ref(),
            chrome.star.upcast_ref(),
            chrome.page_action.upcast_ref(),
        ];
        for widget in widgets {
            let this = Rc::downgrade(self);
            widget.connect_notify_local(None, move |_, _| {
                if let Some(b) = this.upgrade() {
                    b.side_list.redraw();
                }
            });
        }
        for name in [
            "back",
            "forward",
            "toggle-sidebar",
            "toggle-site-adblock",
            "toggle-bookmark",
        ] {
            let Some(action) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            else {
                continue;
            };
            let this = Rc::downgrade(self);
            action.connect_notify_local(None, move |_, _| {
                if let Some(b) = this.upgrade() {
                    b.side_list.redraw();
                }
            });
        }
    }

    /// Does what one of the window's actions does, as its button would.
    pub(super) fn side_action(&self, name: &str) {
        let _ = gtk::prelude::WidgetExt::activate_action(&self.window, name, None);
    }

    /// What the title bar does on a double, middle or right click, as the desktop is set up.
    pub(super) fn title_click(&self, setting: &str, from: &Rc<Surface>) {
        let does = gtk::Settings::default()
            .and_then(|s| s.property::<Option<String>>(setting))
            .unwrap_or_default();
        let toplevel = self.window.surface().and_downcast::<gdk::Toplevel>();
        match does.as_str() {
            "toggle-maximize" | "toggle-maximize-horizontally" | "toggle-maximize-vertically" => {
                if self.window.is_maximized() {
                    self.window.unmaximize();
                } else {
                    self.window.maximize();
                }
            }
            "minimize" => self.window.minimize(),
            "lower" => {
                if let Some(t) = toplevel {
                    t.lower();
                }
            }
            "menu" => {
                if let (Some(t), Some(event)) = (toplevel, from.press()) {
                    if !t.show_window_menu(event) {
                        // The window manager has none: the same few things, as GTK offers.
                        let menu = menu_of(&[
                            ("Minimizar", "window.minimize"),
                            ("Maximizar o restaurar", "window.toggle-maximized"),
                            ("Cerrar", "window.close"),
                        ]);
                        let pop = gtk::PopoverMenu::from_model(Some(&menu));
                        let at = from.pointer();
                        let point = egui::Rect::from_min_size(at, egui::vec2(1.0, 1.0));
                        open_under(&from.root, pop.upcast_ref(), point);
                    }
                }
            }
            _ => {}
        }
    }

    /// Hands the drag of the title bar to the window manager.
    pub(super) fn move_window(&self, from: &Rc<Surface>) {
        let toplevel = self.window.surface().and_downcast::<gdk::Toplevel>();
        let (Some(toplevel), Some(press)) = (toplevel, from.press()) else {
            return;
        };
        if let (Some(device), Some((x, y))) = (press.device(), press.position()) {
            toplevel.begin_move(&device, 1, x, y, press.time());
            // The window manager has the pointer now; the release will not come here.
            from.let_go();
        }
    }

    /// Carries out what the person did in `from`: the sidebar, or a part of the layout with the
    /// tabs on top.
    pub(super) fn side_did(self: &Rc<Self>, outcome: view::Outcome, from: &Rc<Surface>) {
        use view::Outcome;
        let area = from.area.clone();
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
            Outcome::Back => {
                self.side_action("win.back");
                self.focus_page();
            }
            Outcome::Forward => {
                self.side_action("win.forward");
                self.focus_page();
            }
            Outcome::Reload => {
                self.side_action("win.reload");
                self.focus_page();
            }
            Outcome::Menu(button) => {
                let pop = gtk::PopoverMenu::from_model(Some(&main_menu()));
                open_under(&from.root, pop.upcast_ref(), button);
            }
            Outcome::Extensions(button) => {
                let pop = gtk::Popover::new();
                self.fill_ext_popover(&pop);
                open_under(&from.root, &pop, button);
            }
            Outcome::ToggleSidebar => self.side_action("win.toggle-sidebar"),
            Outcome::Address => self.side_action("win.open-spotlight"),
            Outcome::PageAction => self.run_page_action(),
            Outcome::Shield => {
                self.side_action("win.toggle-site-adblock");
                self.focus_page();
            }
            Outcome::Star => {
                self.side_action("win.toggle-bookmark");
                self.focus_page();
            }
            Outcome::MoveWindow => self.move_window(from),
            Outcome::TitleDoubleClick => {
                self.title_click("gtk-titlebar-double-click", from);
            }
            Outcome::TitleMiddleClick => {
                self.title_click("gtk-titlebar-middle-click", from);
            }
            Outcome::TitleRightClick => {
                self.title_click("gtk-titlebar-right-click", from);
            }
            Outcome::Space(id) => {
                self.switch_space(id);
                self.focus_page();
            }
            Outcome::SpaceMenu(id, at) => self.show_space_menu(id, at),
            Outcome::NewSpace => self.new_space(),
            Outcome::Notes(at) => self.show_notes(at),
            Outcome::Library => self.set_library(!self.hist.open_in_sidebar()),
            Outcome::InLibrary(outcome) => self.library_did(outcome),
            Outcome::Assistant => self.side_action("win.toggle-assistant"),
            Outcome::Downloads(_) => self.show_downloads(),
        }
        self.side_list.redraw();
    }
}

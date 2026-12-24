// SPDX-License-Identifier: GPL-3.0-or-later
//! The Spotlight: a centred search box over the page that opens from the address pill. The view
//! is Nodalia UI's (`brujula_nui::spotlight`); this puts it over the page and tells the browser
//! what the person chose.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use brujula_core::suggest::Action;
use brujula_nui::look::{self, Look};
use brujula_nui::spotlight as view;
use nodalia_gtk::gtk::{self, gdk, glib, prelude::*};

use crate::nui::Surface;

/// A row the Spotlight shows.
pub struct Item {
    pub action: Action,
    pub title: String,
    pub detail: String,
    pub icon: &'static str,
    /// The site's own icon, when there is one; it replaces `icon`.
    pub texture: Option<gdk::Texture>,
}

type Query = Box<dyn Fn(&str) -> Vec<Item>>;
type Tiles = Box<dyn Fn() -> Vec<Item>>;
type Closed = Box<dyn Fn(bool)>;
type Activate = Box<dyn Fn(Action)>;

/// What the view and the browser share.
struct State {
    view: RefCell<view::Spotlight>,
    look: RefCell<Look>,
    /// What each row, and each icon, does.
    items: RefCell<Vec<Action>>,
    tile_actions: RefCell<Vec<Action>>,
    open: Cell<bool>,
    query: Query,
    tiles: Tiles,
    activate: Activate,
    /// Called when it closes; `true` if the person chose something.
    on_closed: RefCell<Option<Closed>>,
}

/// How long the graphics memory is kept after closing, so opening again is instant.
const KEEP: std::time::Duration = std::time::Duration::from_secs(20);

pub struct Spotlight {
    /// Dims the window behind the card; a click on it closes.
    pub scrim: gtk::Box,
    /// Only as large as the card and its shadow (see `view::placement`).
    pub root: gtk::Overlay,
    release: RefCell<Option<glib::SourceId>>,
    surface: Rc<Surface>,
    state: Rc<State>,
}

impl Spotlight {
    pub fn new(
        query: impl Fn(&str) -> Vec<Item> + 'static,
        activate: impl Fn(Action) + 'static,
        tiles: impl Fn() -> Vec<Item> + 'static,
    ) -> Rc<Self> {
        let state = Rc::new(State {
            view: RefCell::new(view::Spotlight::new()),
            look: RefCell::new(Look::new(false, "", false)),
            items: RefCell::new(Vec::new()),
            tile_actions: RefCell::new(Vec::new()),
            open: Cell::new(false),
            query: Box::new(query),
            tiles: Box::new(tiles),
            activate: Box::new(activate),
            on_closed: RefCell::new(None),
        });
        let weak = Rc::downgrade(&state);
        let back: Rc<RefCell<Weak<Self>>> = Rc::new(RefCell::new(Weak::new()));
        let me = back.clone();
        let surface = Surface::new(look::fonts(), move |ui| {
            let Some(state) = weak.upgrade() else { return };
            if !state.open.get() {
                return;
            }
            let look = state.look.borrow().clone();
            let outcome = state
                .view
                .borrow_mut()
                .ui(ui, &look, &mut |ctx, text| state.results(ctx, text));
            if let Some(outcome) = outcome {
                // Carried out after the frame: the browser is free to change the window.
                let me = me.borrow().clone();
                glib::spawn_future_local(async move {
                    if let Some(spotlight) = me.upgrade() {
                        spotlight.act(outcome);
                    }
                });
            }
        });
        let root = surface.root.clone();
        root.set_visible(false);
        let scrim = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        scrim.add_css_class("brujula-scrim");
        scrim.set_visible(false);
        state.look.borrow().apply(&surface.context());
        let this = Rc::new(Self {
            scrim,
            root,
            release: RefCell::new(None),
            surface,
            state,
        });
        let click = gtk::GestureClick::new();
        let weak_self = Rc::downgrade(&this);
        click.connect_released(move |_, _, _, _| {
            if let Some(spotlight) = weak_self.upgrade() {
                spotlight.close();
            }
        });
        this.scrim.add_controller(click);
        *back.borrow_mut() = Rc::downgrade(&this);
        this
    }

    pub fn set_on_closed(&self, f: impl Fn(bool) + 'static) {
        *self.state.on_closed.borrow_mut() = Some(Box::new(f));
    }

    /// Takes the window's light or dark and the person's accent.
    pub fn set_look(&self, dark: bool, accent: &str) {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        let look = Look::new(dark, accent, still);
        look.apply(&self.surface.context());
        *self.state.look.borrow_mut() = look;
        self.surface.redraw();
    }

    /// Shows the Spotlight with `initial` selected, so typing replaces it.
    pub fn open(&self, initial: &str) {
        // The context is a new one if the graphics memory was given back.
        self.state.look.borrow().apply(&self.surface.context());
        self.state.view.borrow_mut().open(initial);
        self.state.open.set(true);
        self.surface.forget();
        if let Some(pending) = self.release.take() {
            pending.remove();
        }
        self.scrim.set_visible(true);
        self.root.set_visible(true);
        self.surface.focus();
        self.surface.redraw();
    }

    pub fn is_open(&self) -> bool {
        self.state.open.get()
    }

    pub fn close(self: &Rc<Self>) {
        self.close_with(false);
    }

    fn close_with(self: &Rc<Self>, chosen: bool) {
        if !self.state.open.replace(false) {
            return;
        }
        self.root.set_visible(false);
        self.scrim.set_visible(false);
        // Most of what the bar costs is the graphics card's: it is given back after a while.
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(KEEP, move || {
            let Some(spotlight) = weak.upgrade() else {
                return;
            };
            spotlight.release.take();
            if !spotlight.is_open() {
                spotlight.surface.release();
                crate::memory::give_back();
            }
        });
        if let Some(pending) = self.release.replace(Some(timer)) {
            pending.remove();
        }
        if let Some(f) = self.state.on_closed.borrow().as_ref() {
            f(chosen);
        }
    }

    fn act(self: &Rc<Self>, outcome: view::Outcome) {
        if !self.is_open() {
            return;
        }
        let action = match outcome {
            view::Outcome::Run(i) => self.state.items.borrow().get(i).cloned(),
            view::Outcome::RunTile(i) => self.state.tile_actions.borrow().get(i).cloned(),
            view::Outcome::Close => return self.close(),
        };
        let Some(action) = action else { return };
        self.close_with(true);
        (self.state.activate)(action);
    }
}

impl State {
    /// What the view lists for `text`, keeping what each entry does.
    fn results(&self, ctx: &egui::Context, text: &str) -> view::Results {
        let mut actions = Vec::new();
        let rows = (self.query)(text)
            .into_iter()
            .map(|item| {
                actions.push(item.action);
                view::Row {
                    title: item.title,
                    detail: item.detail,
                    icon: view::icon_name(item.icon).to_owned(),
                    favicon: item.texture.as_ref().map(|t| upload(ctx, t)),
                }
            })
            .collect();
        *self.items.borrow_mut() = actions;

        // The bookmarks show as icons while nothing is typed, and go as soon as there is
        // something to search for.
        let tiles = if text.trim().is_empty() {
            (self.tiles)()
        } else {
            Vec::new()
        };
        let mut actions = Vec::new();
        let tiles = tiles
            .into_iter()
            .map(|item| {
                actions.push(item.action);
                view::Tile {
                    initial: initial(&item.title, &item.detail),
                    favicon: item.texture.as_ref().map(|t| upload(ctx, t)),
                    title: item.title,
                }
            })
            .collect();
        *self.tile_actions.borrow_mut() = actions;
        view::Results { rows, tiles }
    }
}

/// A GTK texture as one of Nodalia UI's.
fn upload(ctx: &egui::Context, texture: &gdk::Texture) -> egui::TextureHandle {
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied);
    let (bytes, stride) = downloader.download_bytes();
    let (width, height) = (
        texture.width().max(0) as usize,
        texture.height().max(0) as usize,
    );
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in bytes.chunks(stride.max(1)).take(height) {
        pixels.extend_from_slice(row.get(..width * 4).unwrap_or_default());
    }
    pixels.resize(width * height * 4, 0);
    ctx.load_texture(
        "favicon",
        egui::ColorImage::from_rgba_premultiplied([width, height], &pixels),
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    )
}

/// The first letter of a bookmark's name, or of its address when the name is empty.
fn initial(title: &str, url: &str) -> String {
    let source = if title.trim().is_empty() {
        url.trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
    } else {
        title.trim()
    };
    source
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

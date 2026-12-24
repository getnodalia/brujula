//! The library: the history, the downloads, the screenshots and the archived tabs (Arc's
//! Library). It takes the place of the list of tabs in the sidebar or, with the tabs on top,
//! drops from the bar; a click on a page opens it in a new tab, on a file opens it with its
//! application. The view is Nodalia UI's (`brujula_nui::library`); this reads what it lists. What
//! the history keeps and how it is cleaned is in `history.rs`; the files are picked in
//! `library.rs`.

use std::path::{Path, PathBuf};

use brujula_nui::library::{self as view, Section};
use brujula_nui::look::Look;
use nodalia_gtk::gtk::gdk_pixbuf::Pixbuf;

use crate::nui::Pictures;
use crate::popup::Popup;

use super::*;

/// How many pages the list shows.
const SHOWN: usize = 200;
/// How many files the downloads and the screenshots show.
const SHOWN_FILES: usize = 60;

/// What a row of the library does when it is clicked.
#[derive(Clone)]
enum Target {
    /// A page of the history: opens in a new tab.
    Page(String),
    /// A download or a screenshot: opens with the application of its type.
    File(std::path::PathBuf),
    /// An archived tab: comes back in the space in front.
    Archived(String),
}

/// What stands for a row, as GTK has it.
enum Face {
    Globe,
    Site(gdk::Texture),
    File,
    Shot(Option<gdk::Texture>),
}

struct Entry {
    title: String,
    detail: String,
    tip: String,
    face: Face,
    target: Target,
}

enum Item {
    /// The heading of a day.
    Day(String),
    Entry(Entry),
}

/// The library: what it shows, and the popover it drops from the bar.
pub(super) struct HistoryUi {
    /// Tabs on top: the button of the bar, which drops the library.
    pub top_button: gtk::MenuButton,
    popover: gtk::Popover,
    /// What the popover draws the library with. In the sidebar, the sidebar draws it.
    popup: Rc<Popup>,
    view: Rc<RefCell<view::Library>>,
    browser: Rc<RefCell<std::rc::Weak<Browser>>>,
    /// Whether it takes the place of the list of tabs in the sidebar.
    open: Cell<bool>,
    section: Cell<Section>,
    /// What is typed in the search of the history.
    query: RefCell<String>,
    /// What the rows show, and what a click on each does.
    items: RefCell<Vec<Item>>,
    /// The previews of the screenshots already read, by file and date.
    previews: RefCell<HashMap<(PathBuf, u64), Option<gdk::Texture>>>,
}

fn history_icon() -> &'static str {
    if nodalia_gtk::has_icon("ndl-history-symbolic") {
        "ndl-history-symbolic"
    } else {
        "document-open-recent-symbolic"
    }
}

/// «Hoy», «Ayer» or the date, for the heading over the pages of a day.
fn day_label(last_ms: u64) -> String {
    let (Ok(then), Ok(now)) = (
        glib::DateTime::from_unix_local(i64::try_from(last_ms / 1000).unwrap_or(0)),
        glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    if then.ymd() == now.ymd() {
        return "Hoy".to_owned();
    }
    if now
        .add_days(-1)
        .is_ok_and(|yesterday| yesterday.ymd() == then.ymd())
    {
        return "Ayer".to_owned();
    }
    then.format("%d/%m/%Y")
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// The preview of a screenshot: its middle, at twice the size it is drawn at, so a tall page
/// does not put its whole height on the graphics card.
fn preview(path: &Path) -> Option<gdk::Texture> {
    let (width, height) = ((view::THUMB.x * 2.0) as i32, (view::THUMB.y * 2.0) as i32);
    let (_, full_w, full_h) = Pixbuf::file_info(path)?;
    let scale = (f64::from(width) / f64::from(full_w.max(1)))
        .max(f64::from(height) / f64::from(full_h.max(1)))
        .min(1.0);
    let scaled = Pixbuf::from_file_at_scale(
        path,
        (f64::from(full_w) * scale).ceil() as i32,
        (f64::from(full_h) * scale).ceil() as i32,
        false,
    )
    .ok()?;
    let (w, h) = (width.min(scaled.width()), height.min(scaled.height()));
    let middle = scaled.new_subpixbuf((scaled.width() - w) / 2, (scaled.height() - h) / 2, w, h);
    // A copy: the part alone, not the whole picture behind it.
    middle.copy().map(|p| side::texture_of(&p))
}

impl HistoryUi {
    pub fn new() -> Self {
        let popover = gtk::Popover::new();
        popover.add_css_class("brujula-history-pop");
        let view: Rc<RefCell<view::Library>> = Rc::default();
        let pictures: Rc<RefCell<Pictures>> = Rc::default();
        let browser: Rc<RefCell<std::rc::Weak<Browser>>> = Rc::default();
        let popup = library_popup(view.clone(), pictures, browser.clone());
        popup.set_size(egui::vec2(340.0, 420.0));
        popover.set_child(Some(&popup.surface.root));
        let top_button = gtk::MenuButton::builder()
            .icon_name(history_icon())
            .tooltip_text("Biblioteca (Ctrl+H)")
            .css_classes(["flat", "brujula-newfolder"])
            .popover(&popover)
            .visible(false)
            .build();
        Self {
            top_button,
            popover,
            popup,
            view,
            browser,
            open: Cell::new(false),
            section: Cell::new(Section::History),
            query: RefCell::new(String::new()),
            items: RefCell::new(Vec::new()),
            previews: RefCell::new(HashMap::new()),
        }
    }

    /// Whether it is showing in place of the list of tabs.
    pub fn open_in_sidebar(&self) -> bool {
        self.open.get()
    }

    /// Whether it is showing, in the sidebar or in the popover.
    fn showing(&self) -> bool {
        self.open.get() || self.popover.is_visible()
    }

    /// What the view draws. `picture` puts a GTK picture on the card of the view that asks.
    pub fn model(
        &self,
        picture: &mut dyn FnMut(gdk::Texture) -> egui::TextureHandle,
        every_row: bool,
    ) -> view::Model {
        let rows = self
            .items
            .borrow()
            .iter()
            .map(|item| match item {
                Item::Day(day) => view::Row::Day(day.clone()),
                Item::Entry(e) => view::Row::Entry(view::Entry {
                    title: e.title.clone(),
                    detail: e.detail.clone(),
                    tip: e.tip.clone(),
                    face: match &e.face {
                        Face::Globe => view::Face::Globe,
                        Face::Site(t) => view::Face::Site(picture(t.clone())),
                        Face::File => view::Face::File,
                        Face::Shot(t) => view::Face::Shot(t.clone().map(&mut *picture)),
                    },
                }),
            })
            .collect();
        let section = self.section.get();
        view::Model {
            section,
            rows: Rc::new(rows),
            empty: match section {
                Section::History if self.query.borrow().trim().is_empty() => {
                    "No hay nada en el historial."
                }
                Section::History => "No hay nada que coincida.",
                Section::Downloads => "No hay descargas en la carpeta Descargas.",
                Section::Captures => "Aún no has capturado ninguna página (Ctrl+Mayús+S).",
                Section::Archive => "No hay pestañas archivadas.",
            },
            every_row,
        }
    }

    /// Takes the window's light or dark and the person's accent.
    pub fn set_look(&self, dark: bool, accent: &str) {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        self.popup.set_look(Look::new(dark, accent, still));
    }
}

/// The library as the popover of the bar draws it.
fn library_popup(
    view: Rc<RefCell<view::Library>>,
    pictures: Rc<RefCell<Pictures>>,
    browser: Rc<RefCell<std::rc::Weak<Browser>>>,
) -> Rc<Popup> {
    let own = browser.clone();
    let uploaded = pictures.clone();
    let popup = Popup::new(
        Look::new(false, "", false),
        move |ui, look| {
            let browser = own.borrow().upgrade()?;
            let ctx = ui.ctx().clone();
            let mut pictures = pictures.borrow_mut();
            let model = browser
                .hist
                .model(&mut |t| pictures.get(&ctx, t), crate::a11y::screen_reader());
            pictures.sweep();
            let area = ui.max_rect().shrink2(egui::vec2(0.0, 4.0));
            view.borrow_mut().ui(ui, look, area, &model)
        },
        move |outcome, _| {
            if let Some(browser) = browser.borrow().upgrade() {
                browser.library_did(outcome);
            }
        },
    );
    popup.on_renewed(move |_| uploaded.borrow_mut().clear());
    popup
}

impl Browser {
    pub(super) fn wire_history_panel(self: &Rc<Self>) {
        *self.hist.browser.borrow_mut() = Rc::downgrade(self);
        let this = Rc::downgrade(self);
        self.hist.popover.connect_show(move |_| {
            let Some(b) = this.upgrade() else { return };
            b.refill_history();
            b.hist.view.borrow_mut().open(&b.hist.query.borrow(), false);
            b.hist.popup.show();
        });
        let this = Rc::downgrade(self);
        self.hist.popover.connect_closed(move |_| {
            let Some(b) = this.upgrade() else { return };
            let this = Rc::downgrade(&b);
            b.hist.popup.closed(move || {
                if let Some(b) = this.upgrade() {
                    b.hist.forget_rows();
                }
            });
        });
        self.place_history(self.horizontal());
    }

    /// The button of the bar is there with the tabs on top; the sidebar has its own.
    pub(super) fn place_history(&self, horizontal: bool) {
        self.hist.top_button.set_visible(horizontal);
        if horizontal {
            self.hist.open.set(false);
            self.hist.forget_rows();
        } else {
            self.hist.popover.popdown();
        }
        self.side_list.redraw();
    }

    /// Shows the library in place of the list of tabs, or goes back to them.
    pub(super) fn set_library(self: &Rc<Self>, open: bool) {
        if self.hist.open.replace(open) == open {
            return;
        }
        if open {
            self.refill_history();
            self.side_list.open_library(&self.hist.query.borrow());
        } else {
            self.hist.forget_rows();
            // The keyboard does not stay where nothing takes it.
            if self.side_list.has_focus() {
                self.focus_page();
            }
            self.side_list.redraw();
        }
    }

    /// Ctrl+H: shows the library or goes back to the tabs.
    pub(super) fn toggle_history(self: &Rc<Self>) {
        if self.horizontal() {
            if self.hist.popover.is_visible() {
                self.hist.popover.popdown();
            } else {
                self.hist.top_button.popup();
            }
        } else {
            self.set_library(!self.hist.open.get());
        }
    }

    /// Carries out what the person did in the library.
    pub(super) fn library_did(self: &Rc<Self>, outcome: view::Outcome) {
        use view::Outcome;
        let ui = &self.hist;
        match outcome {
            Outcome::Back => {
                ui.popover.popdown();
                self.set_library(false);
                self.focus_page();
            }
            Outcome::Leave => {
                ui.popover.popdown();
                self.focus_page();
            }
            Outcome::Show(section) => {
                ui.section.set(section);
                self.refill_history();
            }
            Outcome::Search(query) => {
                *ui.query.borrow_mut() = query;
                self.refill_history();
            }
            Outcome::Edit(edit) => {
                if ui.popover.is_visible() {
                    ui.popup.surface.edit(edit);
                } else {
                    self.side_list.edit(edit);
                }
            }
            Outcome::Open(index) => {
                let target = match ui.items.borrow().get(index) {
                    Some(Item::Entry(e)) => e.target.clone(),
                    _ => return,
                };
                ui.popover.popdown();
                self.set_library(false);
                match target {
                    Target::Page(url) => {
                        self.open_tab(&url, None, true);
                    }
                    Target::Archived(url) => self.change_archive("open", &url),
                    Target::File(path) => {
                        let uri = gio::File::for_path(&path).uri();
                        let _ =
                            gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE);
                    }
                }
            }
        }
        self.hist.popup.surface.redraw();
        self.side_list.redraw();
    }

    /// Reads what the section on show has to list.
    fn refill_history(&self) {
        let ui = &self.hist;
        let items = match ui.section.get() {
            Section::History => self.history_items(),
            Section::Downloads => self.file_items(
                glib::user_special_dir(glib::UserDirectory::Downloads)
                    .unwrap_or_else(glib::home_dir),
                brujula_core::library::is_download,
                false,
            ),
            Section::Captures => self.file_items(
                glib::user_special_dir(glib::UserDirectory::Pictures)
                    .unwrap_or_else(glib::home_dir),
                brujula_core::library::is_capture,
                true,
            ),
            Section::Archive => self.archive_items(),
        };
        *ui.items.borrow_mut() = items;
    }

    /// The downloads and the screenshots: the newest files of their folder.
    fn file_items(&self, dir: PathBuf, keep: fn(&str) -> bool, shots: bool) -> Vec<Item> {
        brujula_core::library::recent_files(&dir, keep, SHOWN_FILES)
            .into_iter()
            .map(|f| {
                let face = if shots {
                    Face::Shot(
                        self.hist
                            .previews
                            .borrow_mut()
                            .entry((f.path.clone(), f.modified))
                            .or_insert_with(|| preview(&f.path))
                            .clone(),
                    )
                } else {
                    Face::File
                };
                Item::Entry(Entry {
                    title: f.name,
                    detail: day_label(f.modified),
                    tip: f.path.to_string_lossy().into_owned(),
                    face,
                    target: Target::File(f.path),
                })
            })
            .collect()
    }

    /// The tabs the archive keeps, newest first.
    fn archive_items(&self) -> Vec<Item> {
        self.archive
            .borrow()
            .items()
            .iter()
            .map(|e| page_item(&e.url, &e.title, Target::Archived(e.url.clone())))
            .collect()
    }

    /// The pages of the history that match what is typed in the search, newest first, under a
    /// heading for each day.
    fn history_items(&self) -> Vec<Item> {
        let query = self.hist.query.borrow().clone();
        let history = self.history.borrow();
        let visits: Vec<_> = if query.trim().is_empty() {
            history.items().iter().take(SHOWN).collect()
        } else {
            history.search(&query, SHOWN)
        };
        let mut items = Vec::with_capacity(visits.len());
        let mut day = String::new();
        for visit in visits {
            let label = day_label(visit.last);
            if label != day {
                day.clone_from(&label);
                items.push(Item::Day(label));
            }
            items.push(page_item(
                &visit.url,
                &visit.title,
                Target::Page(visit.url.clone()),
            ));
        }
        items
    }

    /// The history changed (a page was visited, cleaned): redraws the list if it is showing.
    pub(super) fn history_changed(&self) {
        if self.hist.showing() {
            self.refill_history();
            self.hist.popup.surface.redraw();
            self.side_list.redraw();
        }
    }
}

impl HistoryUi {
    /// Lets go of the rows and the previews, which are read again when it next opens.
    fn forget_rows(&self) {
        if !self.showing() {
            self.items.borrow_mut().clear();
            self.previews.borrow_mut().clear();
        }
    }
}

/// A page, of the history or of the archive.
fn page_item(url: &str, title: &str, target: Target) -> Item {
    let host = host_of(url);
    Item::Entry(Entry {
        title: if title.is_empty() {
            host.clone()
        } else {
            title.to_owned()
        },
        detail: host,
        tip: url.to_owned(),
        // The icon of the site is what is recognised first in a long list.
        face: crate::favicons::lookup(url).map_or(Face::Globe, Face::Site),
        target,
    })
}

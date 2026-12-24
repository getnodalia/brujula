//! The downloads panel: a button (bottom left of the sidebar, in the bar when the tabs are on
//! top) that opens a list of what was downloaded, with its progress, and opens the file or its
//! folder. The rules about what may be saved are in `brujula_core::downloads`.

use std::cell::OnceCell;
use std::path::PathBuf;

use brujula_nui::downloads as view;
use brujula_nui::look::Look;
use webkit6::Download;

use super::*;
use crate::popup::Popup;
use crate::save_download::Decision;

/// How many downloads the list keeps.
const KEEP: usize = 30;

#[derive(Clone, PartialEq)]
enum State {
    Running,
    /// It has arrived and is being looked at.
    Scanning,
    Done,
    Failed(String),
    Cancelled,
    Blocked,
    /// Deleted after the check: why.
    Removed(String),
}

/// One download of the list.
struct Item {
    id: u64,
    download: Download,
    state: Rc<RefCell<State>>,
    /// Where it is being saved, or the name it was refused under.
    destination: Rc<RefCell<Option<PathBuf>>>,
}

impl Item {
    /// What the list shows of it now.
    fn row(&self) -> view::Row {
        let name = self
            .destination
            .borrow()
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Descarga".to_owned());
        let got = self.download.received_data_length();
        let total = self
            .download
            .response()
            .map(|r| r.content_length())
            .unwrap_or(0);
        let state = self.state.borrow();
        let status = match &*state {
            State::Running if total > 0 => {
                format!("{} de {}", glib::format_size(got), glib::format_size(total))
            }
            State::Running => glib::format_size(got).to_string(),
            State::Scanning => "Analizando…".to_owned(),
            State::Done => format!("Completada · {}", glib::format_size(got)),
            State::Removed(why) => format!("Borrada: {why}"),
            State::Failed(why) => format!("No se pudo descargar: {why}"),
            State::Cancelled => "Cancelada".to_owned(),
            State::Blocked => "No descargada: es un programa o un script".to_owned(),
        };
        view::Row {
            id: self.id,
            name,
            status,
            running: *state == State::Running,
            fraction: (total > 0).then(|| (got as f64 / total as f64).clamp(0.0, 1.0) as f32),
            done: *state == State::Done,
        }
    }
}

/// The button and its list.
pub(super) struct DownloadsUi {
    pub button: gtk::MenuButton,
    /// The list, under the button of the bar or under the one the sidebar draws.
    pub popover: gtk::Popover,
    pub slot_top: gtk::Box,
    /// What draws the list in the popover, once the browser is there.
    popup: OnceCell<Rc<Popup>>,
    /// Newest first.
    items: Rc<RefCell<Vec<Item>>>,
    last_id: Cell<u64>,
}

impl DownloadsUi {
    pub fn new() -> Self {
        let popover = gtk::Popover::new();
        popover.add_css_class("brujula-downloads");
        let button = gtk::MenuButton::builder()
            .icon_name("ndl-import-symbolic")
            .tooltip_text("Descargas")
            .css_classes(["flat", "brujula-newfolder"])
            .build();
        let slot_top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        Self {
            button,
            popover,
            slot_top,
            popup: OnceCell::new(),
            items: Rc::default(),
            last_id: Cell::new(0),
        }
    }

    fn model(items: &[Item], every_row: bool) -> view::Model {
        view::Model {
            rows: items.iter().map(Item::row).collect(),
            every_row,
        }
    }

    /// Something in the list changed: sizes the popover to it and draws it, if it is open.
    fn changed(&self) {
        let Some(popup) = self.popup.get() else {
            return;
        };
        if self.popover.is_visible() {
            popup.set_size(view::size(&Self::model(&self.items.borrow(), false)));
            popup.surface.redraw();
        }
    }

    /// Takes what is no longer running off the list.
    fn forget_finished(&self) {
        self.items
            .borrow_mut()
            .retain(|i| matches!(*i.state.borrow(), State::Running | State::Scanning));
    }

    /// Takes the window's light or dark and the person's accent.
    pub fn set_look(&self, dark: bool, accent: &str) {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        if let Some(popup) = self.popup.get() {
            popup.set_look(Look::new(dark, accent, still));
        }
    }

    /// Puts the button where the layout wants it: in the bar on top, or nowhere, as the
    /// sidebar draws its own.
    pub fn place(&self, horizontal: bool) {
        if horizontal == self.button.parent().is_some() {
            return;
        }
        self.popover.popdown();
        if horizontal {
            side::detach(&self.popover);
            self.button.set_popover(Some(&self.popover));
            self.slot_top.append(&self.button);
        } else {
            self.button.set_popover(None::<&gtk::Popover>);
            self.slot_top.remove(&self.button);
        }
    }
}

/// Opens a downloaded file, or the folder it is in.
fn show_file(window: &gtk::Window, path: PathBuf, containing: bool) {
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
    if containing {
        launcher.open_containing_folder(Some(window), gio::Cancellable::NONE, |_| {});
    } else {
        launcher.launch(Some(window), gio::Cancellable::NONE, |_| {});
    }
}

impl Browser {
    /// Downloads go to the user's Downloads folder, without a prompt. The page picks the name,
    /// so it is cleaned, and files that can run (scripts, launchers, installers) are refused: a
    /// page must not be able to drop one where a double click would start it.
    pub(super) fn wire_downloads(self: &Rc<Self>) {
        self.dl.place(self.horizontal());
        self.wire_downloads_list();
        let this = Rc::downgrade(self);
        self.session.connect_download_started(move |_, download| {
            let Some(b) = this.upgrade() else { return };
            b.track_download(download);
        });
    }

    /// The list the popover draws, and what its buttons do.
    fn wire_downloads_list(self: &Rc<Self>) {
        let items = self.dl.items.clone();
        let this = Rc::downgrade(self);
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| {
                let model = DownloadsUi::model(&items.borrow(), crate::a11y::screen_reader());
                view::ui(ui, look, &model)
            },
            move |outcome, _| {
                if let Some(b) = this.upgrade() {
                    b.downloads_did(outcome);
                }
            },
        );
        self.dl.popover.set_child(Some(&popup.surface.root));
        let _ = self.dl.popup.set(popup);
        let this = Rc::downgrade(self);
        self.dl.popover.connect_show(move |_| {
            let Some(b) = this.upgrade() else { return };
            let Some(popup) = b.dl.popup.get() else {
                return;
            };
            popup.set_size(view::size(&DownloadsUi::model(&b.dl.items.borrow(), false)));
            popup.show();
        });
        let this = Rc::downgrade(self);
        self.dl.popover.connect_closed(move |_| {
            if let Some(popup) = this.upgrade().and_then(|b| b.dl.popup.get().cloned()) {
                popup.closed(|| {});
            }
        });
    }

    fn downloads_did(&self, outcome: view::Outcome) {
        use view::Outcome;
        let path = |id| {
            let items = self.dl.items.borrow();
            let item = items.iter().find(|i| i.id == id)?;
            let path = item.destination.borrow().clone();
            path
        };
        let window = self.window.upcast_ref::<gtk::Window>();
        match outcome {
            Outcome::Clear => self.dl.forget_finished(),
            Outcome::Cancel(id) => {
                // Outside the loan of the list: cancelling says so at once.
                let download = self
                    .dl
                    .items
                    .borrow()
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.download.clone());
                if let Some(download) = download {
                    download.cancel();
                }
            }
            Outcome::Open(id) => {
                if let Some(path) = path(id) {
                    show_file(window, path, false);
                }
            }
            Outcome::Folder(id) => {
                if let Some(path) = path(id) {
                    show_file(window, path, true);
                }
            }
            Outcome::Close => self.dl.popover.popdown(),
        }
        self.dl.changed();
    }

    fn track_download(self: &Rc<Self>, download: &Download) {
        let state = Rc::new(RefCell::new(State::Running));
        let destination: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let id = self.dl.last_id.get() + 1;
        self.dl.last_id.set(id);
        let gone: Vec<Download> = {
            // Newest first; the oldest go when there are too many.
            let mut items = self.dl.items.borrow_mut();
            items.insert(
                0,
                Item {
                    id,
                    download: download.clone(),
                    state: state.clone(),
                    destination: destination.clone(),
                },
            );
            let kept = KEEP.min(items.len());
            items
                .split_off(kept)
                .into_iter()
                .filter(|i| *i.state.borrow() == State::Running)
                .map(|i| i.download)
                .collect()
        };
        // Outside the loan of the list: cancelling says so at once.
        for old in gone {
            old.cancel();
        }
        let refresh: Rc<dyn Fn()> = {
            let this = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(b) = this.upgrade() {
                    b.dl.changed();
                }
            })
        };
        refresh();

        let this = Rc::downgrade(self);
        let (st, dest, rf) = (state.clone(), destination.clone(), refresh.clone());
        download.connect_decide_destination(move |d, suggested| {
            let Some(b) = this.upgrade() else {
                d.cancel();
                return true;
            };
            let (st, dest, rf) = (st.clone(), dest.clone(), rf.clone());
            let shown = this.clone();
            crate::save_download::decide(&b.window, d, suggested, move |decision| {
                match decision {
                    Decision::Saving(path) => {
                        *dest.borrow_mut() = Some(path);
                        // The list opens when the download starts, not while a question about it
                        // is still open (its first click would only close the list).
                        if let Some(b) = shown.upgrade() {
                            b.show_downloads();
                        }
                    }
                    Decision::Refused(name) => {
                        *st.borrow_mut() = State::Blocked;
                        *dest.borrow_mut() = Some(PathBuf::from(name));
                    }
                    Decision::Scanning => *st.borrow_mut() = State::Scanning,
                    Decision::Finished => *st.borrow_mut() = State::Done,
                    Decision::Removed(why) => *st.borrow_mut() = State::Removed(why),
                }
                rf();
            });
            true
        });
        let rf = refresh.clone();
        download.connect_received_data(move |_, _| rf());
        let (st, rf) = (state.clone(), refresh.clone());
        download.connect_failed(move |_, error| {
            let mut s = st.borrow_mut();
            if *s == State::Running {
                *s = if error.matches(webkit6::DownloadError::CancelledByUser) {
                    State::Cancelled
                } else {
                    State::Failed(error.message().to_string())
                };
            }
            drop(s);
            rf();
        });
    }
}

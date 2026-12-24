//! Protected video and music (DRM). WebKitGTK cannot play it (see `brujula_core::drm`), so a
//! page that needs it is shown, in its own tab, by Brújula's player (an Electron build with
//! Widevine, downloaded the first time, see `brujula_core::drm_player` and `drm_pane`), or
//! opened in a browser on this computer that carries Widevine.
//!
//! While the player shows a tab, the web view of that tab waits behind it with an empty page.
//! Whatever needs the address, the title or the icon of a page asks `address_of`, `title_of` and
//! `icon_of`, which know where to look.

use super::*;

use std::path::PathBuf;

use brujula_core::drm_embed::{Ask, Event};
use brujula_core::{drm, drm_player};

use super::drm_pane::{Pane, Start, Told};

/// What waits in the view behind the player.
const BLANK: &str = "about:blank";

/// A tab shown by the player.
pub(super) struct DrmTab {
    pub(super) pane: Rc<Pane>,
    /// The page the tab was on before, to go back to it.
    before: Option<webkit6::BackForwardListItem>,
    /// The icon of the site, once the player has it.
    icon: RefCell<Option<gdk::Texture>>,
    /// Whether the window was full screen before the page asked for it.
    was_full: Cell<Option<bool>>,
}

/// Where the player lives.
fn player_root() -> PathBuf {
    drm_player::dir(&paths::root_data_dir())
}

/// Where the player keeps its sessions.
fn drm_profile() -> PathBuf {
    paths::data_dir().join("drm-profile")
}

/// Downloads the player and unpacks it. Runs off the main thread.
fn download_player(root: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let part = drm_player::download_path(root);
    let result = (|| {
        let session = soup::Session::new();
        // Seconds without any traffic before giving up, not the length of the whole download.
        session.set_timeout(60);
        let message = soup::Message::new("GET", drm_player::ZIP_URL).map_err(|e| e.to_string())?;
        let stream = session
            .send(&message, gio::Cancellable::NONE)
            .map_err(|e| e.message().to_owned())?;
        if message.status() != soup::Status::Ok {
            return Err(format!("el servidor respondió {:?}", message.status()));
        }
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut total = 0u64;
        loop {
            let n = stream
                .read(&mut buf, gio::Cancellable::NONE)
                .map_err(|e| e.message().to_owned())?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > drm_player::MAX_ZIP_BYTES {
                return Err("la descarga es demasiado grande".to_owned());
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        drm_player::install(root, &part)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Starts `program` apart from Brújula: the film may play for as long as it lasts.
fn spawn_detached(program: String, args: Vec<String>) -> Result<(), String> {
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    clean_environment(&mut command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    // Reaped when it ends.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The full path of `program` in `PATH` or in the Flatpak launchers, if it is an executable file.
fn locate(program: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.push("/var/lib/flatpak/exports/bin".into());
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::Path::new(&home).join(".local/share/flatpak/exports/bin"));
    }
    // A copy of Brújula inside an AppImage must not find its own bundled tools.
    let appdir = std::env::var("APPDIR").ok();
    dirs.iter()
        .filter(|d| {
            appdir
                .as_deref()
                .is_none_or(|a| !a.is_empty() && !d.starts_with(a))
        })
        .map(|d| d.join(program))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .map(|p| p.to_string_lossy().into_owned())
}

/// What the AppImage added to the environment, taken out: the browser that is started is not
/// part of Brújula and must not load its libraries or its WebKit.
fn clean_environment(command: &mut std::process::Command) {
    let Ok(appdir) = std::env::var("APPDIR") else {
        return;
    };
    for var in [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
        "GIO_EXTRA_MODULES",
        "WEBKIT_EXEC_PATH",
        "WEBKIT_INJECTED_BUNDLE_PATH",
        "GTK_PATH",
        "GTK_EXE_PREFIX",
        "GTK_DATA_PREFIX",
        "GDK_PIXBUF_MODULE_FILE",
        "GSETTINGS_SCHEMA_DIR",
    ] {
        command.env_remove(var);
    }
    for var in ["XDG_DATA_DIRS", "PATH"] {
        if let Some(value) = std::env::var_os(var) {
            let kept: Vec<_> = std::env::split_paths(&value)
                .filter(|p| !p.starts_with(&appdir))
                .collect();
            if let Ok(joined) = std::env::join_paths(kept) {
                command.env(var, joined);
            }
        }
    }
}

impl Browser {
    /// The browsers on this computer that can play protected content.
    pub(super) fn drm_browsers(&self) -> Vec<drm::Found> {
        drm::installed(locate)
    }

    /// What a protected page will do now: the player, a browser, or nothing.
    fn drm_route<'a>(&self, found: &'a [drm::Found]) -> drm::Route<'a> {
        drm::route(
            found,
            &self.settings.borrow().drm_browser,
            drm::player_supported(),
        )
    }

    /// For the preferences page: what can take a protected page and what it will do.
    pub(super) fn drm_view(&self) -> (Vec<(String, String)>, String) {
        let found = self.drm_browsers();
        let summary = match self.drm_route(&found) {
            drm::Route::Player => drm::player_summary(drm_player::installed(&player_root())),
            drm::Route::Browser(_) => drm::summary(&found, &self.settings.borrow().drm_browser),
            drm::Route::Nowhere => drm::summary(&[], ""),
        };
        let mut names: Vec<(String, String)> = Vec::new();
        if drm::player_supported() {
            names.push((drm::PLAYER_ID.to_owned(), drm::PLAYER_NAME.to_owned()));
        }
        names.extend(found.iter().map(|f| (f.id.to_owned(), f.name.to_owned())));
        (names, summary)
    }

    /// Starts the browser for `url`. The page is no longer private there: a private window says so.
    fn drm_launch(&self, url: &str, found: &[drm::Found]) -> Result<String, String> {
        let preferred = self.settings.borrow().drm_browser.clone();
        let browser = drm::choose(found, &preferred)
            .ok_or("No hay ningún navegador con Widevine instalado.")?;
        let (program, args) = drm::command(browser, url)?;
        spawn_detached(program, args)?;
        Ok(browser.name.to_owned())
    }

    /// How to start the player; it has to be installed.
    fn drm_start(&self) -> Start {
        let passkeys = self.settings.borrow().passkeys_enabled;
        Rc::new(move |frames| {
            let root = player_root();
            // The page it runs belongs to this version of Brújula: written at every start.
            let script = passkeys.then_some(super::passkeys::PAGE_SCRIPT);
            drm_player::write_launcher(&root, script)?;
            // Without a folder of its own Electron uses one that any other program built on it
            // may share (`~/.config/Electron`).
            let own = drm_profile();
            let (program, args) = drm_player::command(&root, &own)?;
            let mut command = std::process::Command::new(program);
            command.args(args).env(drm_player::FRAMES_VAR, frames);
            clean_environment(&mut command);
            Ok(command)
        })
    }

    pub(super) fn in_drm(&self, id: TabId) -> bool {
        self.drm_tabs.borrow().contains_key(&id)
    }

    fn drm_pane(&self, id: TabId) -> Option<Rc<Pane>> {
        self.drm_tabs.borrow().get(&id).map(|t| t.pane.clone())
    }

    fn drm_front(&self) -> Option<(TabId, Rc<Pane>)> {
        let id = self.model.borrow().selected()?;
        Some((id, self.drm_pane(id)?))
    }

    /// Puts `new` where the page `old` of a tab is: the stack, the split view or its window. `old`
    /// waits in the stack, out of sight: WebKit can crash when a view that is loading is taken
    /// out of its window.
    fn swap_page(&self, id: TabId, old: &gtk::Widget, new: &gtk::Widget) {
        let name = format!("tab-{}", id.0);
        let behind = format!("behind-{}", id.0);
        if new.parent().is_some() {
            self.stack.remove(new);
        }
        if let Some((a, _)) = self.split_pair().filter(|_| self.in_split(id)) {
            if a == id {
                self.split_paned.set_start_child(Some(new));
            } else {
                self.split_paned.set_end_child(Some(new));
            }
            self.stack.add_named(old, Some(&behind));
            return;
        }
        if let Some(f) = self.floats.borrow().get(&id) {
            f.window.set_child(Some(new));
            self.stack.add_named(old, Some(&behind));
            return;
        }
        self.stack.page(old).set_name(&behind);
        self.stack.add_named(new, Some(&name));
        if self.model.borrow().selected() == Some(id) {
            self.show_page(id);
        }
    }

    /// Shows `url` in the tab with the player.
    fn drm_enter(self: &Rc<Self>, id: TabId, url: &str) {
        if let Some(pane) = self.drm_pane(id) {
            pane.load(url);
            return;
        }
        let Some(view) = self.views.borrow().get(&id).cloned() else {
            return;
        };
        let zoom = brujula_core::adblock::normalize_host(url)
            .map_or(brujula_core::zoom::DEFAULT, |h| self.zooms.borrow().get(&h));
        let this = Rc::downgrade(self);
        let pane = Pane::new(
            url,
            self.private,
            view.is_muted(),
            f64::from(zoom) / 100.0,
            self.drm_start(),
            Box::new(move |told| {
                if let Some(b) = this.upgrade() {
                    b.drm_told_by(id, told);
                }
            }),
        );
        self.follow_focus(id, &pane.root);
        let p = Rc::downgrade(&pane);
        view.connect_is_muted_notify(move |v| {
            if let Some(p) = p.upgrade() {
                p.set_muted(v.is_muted());
            }
        });
        let p = Rc::downgrade(&pane);
        view.connect_zoom_level_notify(move |v| {
            if let Some(p) = p.upgrade() {
                p.set_zoom(v.zoom_level());
            }
        });
        let page = pane.root.clone().upcast::<gtk::Widget>();
        self.drm_tabs.borrow_mut().insert(
            id,
            DrmTab {
                pane,
                before: view.back_forward_list().and_then(|l| l.back_item()),
                icon: RefCell::new(view.favicon().or_else(|| {
                    // The icons kept on disk are those of the ordinary window.
                    (!self.private).then(|| favicons::lookup(url)).flatten()
                })),
                was_full: Cell::new(None),
            },
        );
        self.swap_page(id, view.upcast_ref(), &page);
        // The page must not go on by itself back there.
        view.load_uri(BLANK);
        self.drm_page(id, url.to_owned(), String::new());
        if self.model.borrow().selected() == Some(id) {
            self.drm_focus(id);
        }
    }

    /// Takes the player out of a tab and puts its web view back.
    pub(super) fn drm_leave(self: &Rc<Self>, id: TabId) {
        self.drm_fullscreen(id, false);
        let Some(tab) = self.drm_tabs.borrow_mut().remove(&id) else {
            return;
        };
        if let Some(view) = self.views.borrow().get(&id).cloned() {
            self.swap_page(id, tab.pane.root.upcast_ref(), view.upcast_ref());
            // The picture has no more to show.
            if tab.pane.root.parent().is_some() {
                self.stack.remove(&tab.pane.root);
            }
        }
        self.set_audible(id, false);
        // A tab in the background may leave the player too: what is being typed keeps the keys.
        if self.model.borrow().selected() == Some(id) {
            self.focus_page();
            self.sync_chrome();
        }
    }

    /// The tab is closing.
    pub(super) fn drm_close(self: &Rc<Self>, id: TabId) {
        if self.in_drm(id) {
            self.drm_leave(id);
        }
    }

    /// Back to Brújula's own engine: until Brújula closes for a site of the list, and for good
    /// for one that the person had added.
    fn drm_to_plain(self: &Rc<Self>, id: TabId) {
        let Some(url) = self.drm_pane(id).map(|p| p.url()) else {
            return;
        };
        if let Some(host) = drm::needs_drm(&url, &self.settings.borrow().drm_sites) {
            let added = {
                let sites = &mut self.settings.borrow_mut().drm_sites;
                let before = sites.len();
                sites.retain(|h| *h != host);
                sites.len() != before
            };
            if added {
                self.save_settings();
            }
            self.drm_plain.borrow_mut().insert(host);
        }
        self.drm_leave(id);
        if let Some(view) = self.views.borrow().get(&id) {
            view.load_uri(&url);
        }
    }

    /// The address and the title of the page of `view`, when the player shows it.
    pub(super) fn drm_page_of(&self, view: &WebView) -> Option<(String, String)> {
        let id = self.id_of(view)?;
        let url = self.drm_pane(id)?.url();
        let title = self.model.borrow().get(id).map(|t| t.title.clone());
        Some((url, title.unwrap_or_default()))
    }

    /// Another site has another icon.
    fn drm_keep_icon(&self, id: TabId, url: &str) {
        let before = self.model.borrow().get(id).map(|t| host_of(&t.url));
        if before.is_none_or(|h| h == host_of(url)) {
            return;
        }
        if let Some(t) = self.drm_tabs.borrow().get(&id) {
            t.icon
                .replace((!self.private).then(|| favicons::lookup(url)).flatten());
        }
    }

    pub(super) fn drm_icon(&self, id: TabId) -> Option<gdk::Texture> {
        self.drm_tabs.borrow().get(&id)?.icon.borrow().clone()
    }

    /// The view of a tab began to show something. When it is not the empty page, somebody sent
    /// the tab elsewhere and the player has no more to do in it.
    pub(super) fn drm_committed(self: &Rc<Self>, view: &WebView) {
        let Some(id) = self.id_of(view).filter(|id| self.in_drm(*id)) else {
            return;
        };
        if let Some(url) = view.uri().filter(|u| u != BLANK) {
            self.drm_leave(id);
            let title = view.title().map(|t| t.to_string()).unwrap_or_default();
            self.drm_page(id, url.to_string(), title);
        }
    }

    fn drm_page(self: &Rc<Self>, id: TabId, url: String, title: String) {
        let changes = self.model.borrow_mut().update(id, |t| {
            t.url = url;
            if !title.is_empty() {
                t.title = title;
            }
        });
        self.apply(changes);
        if self.model.borrow().selected() == Some(id) {
            self.update_nav();
        }
    }

    /// What the player says about a tab.
    fn drm_told_by(self: &Rc<Self>, id: TabId, told: Told) {
        match told {
            Told::Leave => self.drm_to_plain(id),
            Told::NoWidevine => self.toast.show(
                Some(id),
                "ndl-shield-check-symbolic",
                "El reproductor no pudo preparar Widevine: el vídeo protegido puede no verse. Comprueba la conexión y vuelve a abrir la pestaña.",
                Vec::new(),
            ),
            Told::Page(Event::Page { url, .. })
                if drm::plays_plain(&url) && !self.drm_was_plain(id) =>
            {
                // A link led to a site that has no need of the player: it goes on in the tab.
                self.drm_leave(id);
                if let Some(view) = self.views.borrow().get(&id) {
                    view.load_uri(&url);
                }
            }
            Told::Page(Event::Page { url, title, .. }) => {
                if drm::google_refused(&url) {
                    self.toast.show(
                        Some(id),
                        "ndl-shield-check-symbolic",
                        drm::GOOGLE_REFUSED,
                        Vec::new(),
                    );
                }
                self.drm_keep_icon(id, &url);
                self.drm_page(id, url.clone(), title.clone());
                self.record_address(&url, &title);
            }
            Told::Page(Event::Icon(png)) => {
                let Ok(icon) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)) else {
                    return;
                };
                if let Some(t) = self.drm_tabs.borrow().get(&id) {
                    if !self.private {
                        favicons::remember(&t.pane.url(), &icon);
                    }
                    t.icon.replace(Some(icon));
                }
                self.side_list.redraw();
                self.schedule_essentials();
            }
            Told::Page(Event::Loading(on)) => {
                let changes = self.model.borrow_mut().update(id, |t| t.loading = on);
                self.apply(changes);
            }
            Told::Page(Event::Failed(_)) => {
                let changes = self.model.borrow_mut().update(id, |t| t.loading = false);
                self.apply(changes);
            }
            Told::Page(Event::Audible(on)) => self.set_audible(id, on),
            Told::Page(Event::Fullscreen(on)) => self.drm_fullscreen(id, on),
            Told::Page(Event::Open(url)) => {
                self.open_tab(&url, Some(id), true);
            }
            Told::Page(Event::Closed) => self.close_tab(id),
            Told::Page(Event::Passkey(asked)) => {
                let Some(pane) = self.drm_pane(id) else { return };
                let name = asked.id.clone();
                let done = Box::new(move |answer| pane.ask(&Ask::Passkey(name, answer)));
                self.pk_from_player(id, asked, done);
            }
            Told::Page(Event::PasskeyCancelled(name)) => self.pk_cancel(&name),
            Told::Page(Event::Frame { .. } | Event::Cursor(_) | Event::Copied(_)) => {}
        }
    }

    /// Whether the page of a tab, until now, was of a site without DRM: the person asked for the
    /// player there (a film bought on YouTube has DRM).
    fn drm_was_plain(&self, id: TabId) -> bool {
        self.model
            .borrow()
            .get(id)
            .is_some_and(|t| drm::plays_plain(&t.url))
    }

    /// The page asked for the full screen, or left it.
    fn drm_fullscreen(&self, id: TabId, on: bool) {
        let tabs = self.drm_tabs.borrow();
        let Some(tab) = tabs.get(&id) else { return };
        let floating = self.floats.borrow().get(&id).map(|f| f.window.clone());
        let window = floating
            .clone()
            .unwrap_or_else(|| self.window.clone().upcast());
        if on {
            if tab.was_full.get().is_none() {
                self.toast.hide();
                tab.was_full.set(Some(window.is_fullscreen()));
                if floating.is_none() {
                    self.set_web_fullscreen(true);
                }
                window.fullscreen();
            }
        } else if let Some(was) = tab.was_full.take() {
            if floating.is_none() {
                self.set_web_fullscreen(false);
            }
            if !was {
                window.unfullscreen();
            }
        }
    }

    pub(super) fn drm_focus(&self, id: TabId) -> bool {
        let pane = self.drm_pane(id);
        if let Some(p) = &pane {
            p.focus();
        }
        pane.is_some()
    }

    pub(super) fn drm_reload(&self, id: Option<TabId>) -> bool {
        let pane = id.and_then(|id| self.drm_pane(id));
        if let Some(p) = &pane {
            p.ask(&Ask::Reload);
        }
        pane.is_some()
    }

    /// Whether the tab in front can go back and forward, when the player shows it.
    pub(super) fn drm_nav(&self) -> Option<(bool, bool)> {
        let id = self.model.borrow().selected()?;
        let tabs = self.drm_tabs.borrow();
        let t = tabs.get(&id)?;
        Some((
            t.pane.back.get() || t.before.is_some(),
            t.pane.forward.get(),
        ))
    }

    /// Back or forward in the player; false when it does not show the tab in front. Going back
    /// from its first page returns to where the tab was before.
    pub(super) fn drm_go(self: &Rc<Self>, back: bool) -> bool {
        let Some((id, pane)) = self.drm_front() else {
            return false;
        };
        if !back {
            pane.ask(&Ask::Forward);
        } else if pane.back.get() {
            pane.ask(&Ask::Back);
        } else {
            let before = self
                .drm_tabs
                .borrow()
                .get(&id)
                .and_then(|t| t.before.clone());
            if let Some(item) = before {
                self.drm_leave(id);
                if let Some(view) = self.views.borrow().get(&id) {
                    view.go_to_back_forward_list_item(&item);
                }
            }
        }
        true
    }

    /// An address for the tab in front: another protected page stays in the player.
    pub(super) fn drm_navigate(&self, url: &str) -> bool {
        let Some((_, pane)) = self.drm_front() else {
            return false;
        };
        let stays = drm::needs_drm(url, &self.settings.borrow().drm_sites)
            .is_some_and(|h| !self.drm_plain.borrow().contains(&h));
        if stays {
            pane.load(url);
        }
        stays
    }

    /// A tab that loaded in the background is looked at when it comes to the front.
    pub(super) fn drm_check_soon(self: &Rc<Self>, id: TabId) {
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(b) = this.upgrade() else { return };
            let view = b.views.borrow().get(&id).cloned();
            if let Some(v) = view {
                b.drm_check(&v);
            }
        });
    }

    /// Downloads the player, then shows `url` with it in its tab.
    fn drm_install_player(self: &Rc<Self>, id: TabId, url: String) {
        if self.drm_installing.replace(true) {
            return;
        }
        self.toast.show(
            None,
            "ndl-shield-check-symbolic",
            "Descargando el reproductor de Brújula (unos 125 MB)…",
            Vec::new(),
        );
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(|| download_player(&player_root())).await;
            this.drm_installing.set(false);
            match result {
                Ok(Ok(())) => {
                    this.toast
                        .flash("ndl-shield-check-symbolic", "Reproductor de Brújula listo");
                    if let Some(now) = this.drm_still_at(id, &url) {
                        this.drm_enter(id, &now);
                    }
                }
                Ok(Err(why)) => {
                    this.toast.hide();
                    dialogs::notice(
                        &this.window,
                        "No se pudo instalar el reproductor",
                        &format!("{why}. Puedes abrir la página en otro navegador desde el aviso."),
                    );
                }
                Err(_) => {
                    this.toast.hide();
                    dialogs::notice(
                        &this.window,
                        "No se pudo instalar el reproductor",
                        "La descarga se interrumpió.",
                    );
                }
            }
        });
    }

    /// Where a tab is now, if it has not left the site of `url`. The address itself may well be
    /// another one: a site rewrites it as it loads, and the player takes a while to download.
    fn drm_still_at(&self, id: TabId, url: &str) -> Option<String> {
        let now = self.model.borrow().get(id)?.url.clone();
        drm::same_site(&now, url).then_some(now)
    }

    /// The page in front, shown with support for DRM; it also marks the site, so it is shown that
    /// way next time (not one that plays without DRM). In the player already, it goes back to the ordinary engine.
    pub(super) fn drm_open_current(self: &Rc<Self>) {
        if let Some((id, _)) = self.drm_front() {
            self.drm_to_plain(id);
            return;
        }
        let Some(url) = self.current_view().and_then(|v| v.uri()) else {
            return;
        };
        let url = url.to_string();
        if let Some(host) = drm::needs_drm(&url, &self.settings.borrow().drm_sites) {
            self.drm_plain.borrow_mut().remove(&host);
        }
        if self.drm_open(&url, true) {
            if let Some(host) = brujula_core::adblock::normalize_host(&url) {
                let known = drm::needs_drm(&url, &self.settings.borrow().drm_sites).is_some();
                if !known
                    && !drm::plain_host(&host)
                    && drm::remember(&mut self.settings.borrow_mut().drm_sites, &host)
                {
                    self.save_settings();
                }
            }
        }
    }

    /// Shows `url`, the page in front, with the player or opens it in a browser with Widevine; false (after saying why) if it
    /// could not. The player may first have to be downloaded: then this is true at once.
    fn drm_open(self: &Rc<Self>, url: &str, say_failure: bool) -> bool {
        let found = self.drm_browsers();
        let front = self.model.borrow().selected();
        let result = match (self.drm_route(&found), front) {
            (drm::Route::Player, Some(id)) => {
                if brujula_core::drm_embed::web_address(url).is_none() {
                    Err("Solo se pueden abrir páginas web.".to_owned())
                } else if drm_player::installed(&player_root()) {
                    self.drm_enter(id, url);
                    Ok(())
                } else {
                    self.drm_install_player(id, url.to_owned());
                    Ok(())
                }
            }
            (drm::Route::Player, None) => Err("No hay ninguna pestaña abierta.".to_owned()),
            (drm::Route::Browser(_), _) => self.drm_launch(url, &found).map(|_| ()),
            (drm::Route::Nowhere, _) => {
                Err("No hay ningún navegador con Widevine instalado.".to_owned())
            }
        };
        match result {
            Ok(()) => true,
            Err(why) => {
                if say_failure {
                    dialogs::notice(&self.window, "No se pudo abrir", &why);
                }
                false
            }
        }
    }

    /// Called when a page has started to arrive: a protected one goes to the player, if it is
    /// here. What was done, or what can be, is told once per site per session.
    pub(super) fn drm_check(self: &Rc<Self>, view: &WebView) {
        let Some(id) = self.id_of(view) else { return };
        if self.model.borrow().selected() != Some(id)
            || shows_own_page(view)
            || self.in_drm(id)
            || self.lazy.borrow().contains_key(&id)
        {
            return;
        }
        let Some(url) = view.uri().map(|u| u.to_string()) else {
            return;
        };
        let (notice, host, silenced) = {
            let s = self.settings.borrow();
            let host = drm::needs_drm(&url, &s.drm_sites);
            let silenced = host.as_ref().is_some_and(|h| s.drm_silenced.contains(h));
            (s.drm_notice, host, silenced)
        };
        let Some(host) = host.filter(|_| notice) else {
            return;
        };
        if self.drm_plain.borrow().contains(&host) {
            return;
        }
        let found = self.drm_browsers();
        let route = self.drm_route(&found);
        let ready = drm_player::installed(&player_root());
        let first = self.drm_told.borrow_mut().insert(host.clone());
        if ready && matches!(route, drm::Route::Player) {
            // Not from inside the signal of the view it takes the place of.
            let this = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                let Some(b) = this.upgrade() else { return };
                if b.in_drm(id) {
                    return;
                }
                if let Some(now) = b.drm_still_at(id, &url) {
                    // The sessions of the player are news only until it has some.
                    let new = !drm_profile().exists();
                    b.drm_enter(id, &now);
                    if first && new {
                        b.drm_say_shown(id, &host);
                    }
                }
            });
            return;
        }
        // «No avisar» is about this offer: with the player here, protected pages just open.
        if !first || silenced {
            return;
        }
        let text = match route {
            drm::Route::Player => drm::player_notice(&host),
            drm::Route::Browser(b) => drm::notice(&host, Some(b)),
            drm::Route::Nowhere => drm::notice(&host, None),
        };
        let mut actions: Vec<toast::ToastAction> = Vec::new();
        // The main button follows the route; with the player as the route, the best browser
        // stays one click away.
        let mut offered: Vec<(String, bool)> /* label, is the main button */ = Vec::new();
        match route {
            drm::Route::Player => {
                offered.push(("Instalar y ver aquí".to_owned(), true));
                let preferred = self.settings.borrow().drm_browser.clone();
                if let Some(c) = drm::choose(&found, &preferred) {
                    offered.push((format!("Abrir en {}", c.name), false));
                }
            }
            drm::Route::Browser(c) => offered.push((format!("Abrir en {}", c.name), true)),
            drm::Route::Nowhere => {}
        }
        for (label, main) in offered {
            let this = Rc::downgrade(self);
            let page = url.clone();
            // The player keeps nothing of a private tab; another browser does.
            let here = main && matches!(route, drm::Route::Player);
            let label = if self.private && !here {
                format!("{label} (no será privado)")
            } else {
                label
            };
            actions.push((
                label,
                main,
                Box::new(move || {
                    if let Some(b) = this.upgrade() {
                        if main {
                            b.drm_open(&page, true);
                        } else {
                            // The second button is a browser, whatever the route says.
                            let found = b.drm_browsers();
                            if let Err(why) = b.drm_launch(&page, &found) {
                                dialogs::notice(&b.window, "No se pudo abrir", &why);
                            }
                        }
                    }
                }),
            ));
        }
        let this = Rc::downgrade(self);
        let silenced = host.clone();
        actions.push((
            "No avisar de este sitio".to_owned(),
            false,
            Box::new(move || {
                if let Some(b) = this.upgrade() {
                    if drm::remember(&mut b.settings.borrow_mut().drm_silenced, &silenced) {
                        b.save_settings();
                    }
                }
            }),
        ));
        self.toast
            .show(Some(id), "ndl-shield-check-symbolic", &text, actions);
    }

    /// The first time the player is used: that it is, and that accounts are asked for again. It
    /// leaves by itself, because it lies over the controls of the video.
    fn drm_say_shown(self: &Rc<Self>, id: TabId, host: &str) {
        self.toast.show(
            Some(id),
            "ndl-shield-check-symbolic",
            &drm::player_shown(host),
            Vec::new(),
        );
        self.toast.hide_after(std::time::Duration::from_secs(8));
    }
}

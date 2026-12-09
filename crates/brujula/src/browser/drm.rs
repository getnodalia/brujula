//! Protected video and music (DRM). WebKitGTK cannot play it (see `brujula_core::drm`), so a
//! page that needs it gets a notice and is opened in Brújula's own player (an Electron build
//! with Widevine, downloaded the first time, see `brujula_core::drm_player`) or in a browser on
//! this computer that carries Widevine.

use super::*;

use std::path::PathBuf;

use brujula_core::{drm, drm_player};

/// Where the player lives.
fn player_root() -> PathBuf {
    drm_player::dir(&paths::root_data_dir())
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

    /// Starts the player for `url`; it has to be installed.
    fn drm_launch_player(url: &str) -> Result<(), String> {
        let root = player_root();
        // The page it runs belongs to this version of Brújula: written at every start.
        drm_player::write_launcher(&root)?;
        let (program, args) = drm_player::command(&root, url)?;
        spawn_detached(program, args)
    }

    /// Downloads the player, then opens `url` in it (when there is one).
    fn drm_install_player(self: &Rc<Self>, url: Option<String>) {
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
                    if let Some(url) = url {
                        if let Err(why) = Self::drm_launch_player(&url) {
                            dialogs::notice(&this.window, "No se pudo abrir", &why);
                        }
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

    /// The page in front, handed to a browser with Widevine; it also marks the site, so the
    /// notice comes next time.
    pub(super) fn drm_open_current(self: &Rc<Self>) {
        let Some(url) = self.current_view().and_then(|v| v.uri()) else {
            return;
        };
        let url = url.to_string();
        if self.drm_open(&url, true) {
            if let Some(host) = brujula_core::adblock::normalize_host(&url) {
                let known = drm::needs_drm(&url, &self.settings.borrow().drm_sites).is_some();
                if !known && drm::remember(&mut self.settings.borrow_mut().drm_sites, &host) {
                    self.save_settings();
                }
            }
        }
    }

    /// Opens `url` in the player or in a browser with Widevine; false (after saying why) if it
    /// could not. The player may first have to be downloaded: then this is true at once.
    fn drm_open(self: &Rc<Self>, url: &str, say_failure: bool) -> bool {
        let found = self.drm_browsers();
        let result = match self.drm_route(&found) {
            drm::Route::Player if drm_player::installed(&player_root()) => {
                Self::drm_launch_player(url)
            }
            drm::Route::Player => {
                self.drm_install_player(Some(url.to_owned()));
                Ok(())
            }
            drm::Route::Browser(_) => self.drm_launch(url, &found).map(|_| ()),
            drm::Route::Nowhere => {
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

    /// Called when a page has started to arrive: tells about DRM, once per site per session.
    pub(super) fn drm_check(self: &Rc<Self>, view: &WebView) {
        let Some(id) = self.id_of(view) else { return };
        if self.model.borrow().selected() != Some(id) || shows_own_page(view) {
            return;
        }
        let Some(url) = view.uri().map(|u| u.to_string()) else {
            return;
        };
        let (notice, host) = {
            let s = self.settings.borrow();
            let host = drm::needs_drm(&url, &s.drm_sites);
            (
                s.drm_notice,
                host.filter(|h| !s.drm_silenced.iter().any(|x| x == h)),
            )
        };
        let Some(host) = host.filter(|_| notice) else {
            return;
        };
        if !self.drm_told.borrow_mut().insert(host.clone()) {
            return;
        }
        let found = self.drm_browsers();
        let route = self.drm_route(&found);
        let ready = drm_player::installed(&player_root());
        let text = match route {
            drm::Route::Player => drm::player_notice(&host, ready),
            drm::Route::Browser(b) => drm::notice(&host, Some(b)),
            drm::Route::Nowhere => drm::notice(&host, None),
        };
        let mut actions: Vec<toast::ToastAction> = Vec::new();
        // The main button follows the route; with the player as the route, the best browser
        // stays one click away.
        let mut offered: Vec<(String, bool)> /* label, is the main button */ = Vec::new();
        match route {
            drm::Route::Player => {
                let label = if ready {
                    "Abrir en el reproductor"
                } else {
                    "Instalar y abrir"
                };
                offered.push((label.to_owned(), true));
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
            let label = if self.private {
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
}

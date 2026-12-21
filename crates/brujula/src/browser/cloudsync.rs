//! Synchronisation through the cloud accounts of the desktop, a folder, a WebDAV server or an
//! rclone remote: which one, when to run, the phrase that seals everything, and putting what other devices say into the
//! window. The files, the key and the merge are in `brujula_core::sync` and
//! `brujula_core::synckey`; the storage is a folder the system has mounted (`syncstore`), a
//! WebDAV server (`webdav`, sent with libsoup by `davtransport`) or rclone (`rclone`).
//!
//! The key that seals the files lives in the system keyring (the phrase is typed once per
//! device and never stored). Until a device has it, nothing is uploaded or read.

use super::*;

use brujula_core::cloud::{self, Account};
use brujula_core::rclone::{self, Rclone};
use brujula_core::sync::{
    self, Category, ExchangeError, Local, Own, Peers, Plain, Snapshot, Stores, Write,
};
use brujula_core::synckey::{DataKey, KeyFile, MIN_PHRASE};
use brujula_core::syncstore::{DirStore, Store};
use brujula_core::webdav::{self, WebDav};

use super::davtransport::SoupTransport;
use zeroize::Zeroizing;

/// What the sync of this window knows about its key.
#[derive(Default)]
pub(super) struct SyncKeys {
    /// The key that seals the files, once this device has it.
    key: RefCell<Option<DataKey>>,
    /// The key file as the cloud folder holds it (empty until this device has seen it).
    text: RefCell<String>,
    /// The keyring was asked already: its answer does not change by asking again.
    keyring_asked: Cell<bool>,
    /// The other devices' files as of the last round.
    peers: RefCell<Peers>,
    /// What this device last wrote of each category, so an unchanged state is not uploaded again.
    sent: RefCell<HashMap<Category, [u8; 32]>>,
    /// The app password of the WebDAV server, once this window has it.
    dav_password: RefCell<Option<Zeroizing<String>>>,
    /// The keyring was asked for it already.
    dav_asked: Cell<bool>,
    /// The place the last round used (account, folder, server or remote).
    place: RefCell<String>,
}

/// Where the files of a round are: it can be sent to a worker thread, where the store is made.
#[derive(Clone)]
enum Target {
    Folder(std::path::PathBuf),
    Dav {
        url: String,
        user: String,
        password: Zeroizing<String>,
    },
    Rclone(String),
}

impl Target {
    fn store(&self) -> Result<Box<dyn Store>, String> {
        Ok(match self {
            Self::Folder(dir) => Box::new(DirStore::new(dir)),
            Self::Dav {
                url,
                user,
                password,
            } => Box::new(WebDav::new(url, user, password, SoupTransport)?),
            Self::Rclone(remote) => Box::new(Rclone::new(RCLONE, remote)?),
        })
    }
}

/// The user's rclone, from `PATH`.
const RCLONE: &str = "rclone";

/// Makes the folder and lists it, in a thread of its own: whether a new place can be used.
async fn try_target(target: Target) -> Result<(), String> {
    gio::spawn_blocking(move || {
        let store = target.store()?;
        store.ensure()?;
        store.list().map(|_| ())
    })
    .await
    .unwrap_or_else(|_| Err(String::new()))
}

/// How often a round runs on its own.
const ROUND_SECONDS: u32 = 45;

/// The home directory the accounts are looked up in. `BRUJULA_SYNC_HOME` is for tests only.
fn home() -> std::path::PathBuf {
    std::env::var_os("BRUJULA_SYNC_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(glib::home_dir)
}

fn accounts() -> Vec<Account> {
    std::fs::read_to_string(home().join(cloud::ACCOUNTS_FILE))
        .map(|t| cloud::parse_accounts(&t))
        .unwrap_or_default()
}

/// Whether the account's folder is a live mount. A cloud that is not connected leaves an
/// ordinary empty folder behind, and writing there would fill the local disk instead.
/// `BRUJULA_SYNC_SKIP_MOUNT_CHECK` is for tests only.
fn mounted(dir: &std::path::Path) -> bool {
    if std::env::var_os("BRUJULA_SYNC_SKIP_MOUNT_CHECK").is_some() {
        return dir.is_dir();
    }
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    std::fs::read_to_string("/proc/self/mountinfo")
        .is_ok_and(|info| cloud::is_mounted(&info, &real))
}

/// The folders of file-sync clients in the home directory that exist, in a fixed order: the page
/// names one by its place in this list.
fn offered_folders() -> Vec<String> {
    let home = home();
    cloud::KNOWN_SYNC_FOLDERS
        .iter()
        .map(|name| home.join(name))
        .filter(|p| p.is_dir())
        .filter_map(|p| p.to_str().map(str::to_owned))
        .filter(|p| cloud::valid_folder(p))
        .collect()
}

impl Browser {
    /// Acts on what the page asked for the folder: the system's dialog, one the browser offered,
    /// or no folder.
    pub(super) fn choose_sync_folder(self: &Rc<Self>, choice: prefs::FolderChoice) {
        match choice {
            prefs::FolderChoice::Forget => {}
            prefs::FolderChoice::Offered(i) => {
                if let Some(path) = offered_folders().into_iter().nth(i) {
                    self.use_sync_folder(&path);
                }
            }
            prefs::FolderChoice::Dialog => {
                let dialog = gtk::FileDialog::builder()
                    .title("Carpeta para sincronizar")
                    .modal(true)
                    .build();
                dialog.set_initial_folder(Some(&gio::File::for_path(home())));
                let this = self.clone();
                dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
                    if let Some(path) = result.ok().and_then(|f| f.path()) {
                        if let Some(path) = path.to_str() {
                            this.use_sync_folder(path);
                        }
                    }
                });
            }
        }
    }

    /// Asks for the address, the user and the app password of a WebDAV folder, tries them, and
    /// syncs there from now on.
    fn sync_dav_setup(self: &Rc<Self>) {
        let current = self.settings.borrow().sync.webdav.clone();
        let this = self.clone();
        dialogs::ask_text(
            &self.window,
            "Servidor WebDAV",
            "La dirección de una carpeta WebDAV. En Nextcloud es https://tu-nube/remote.php/dav/files/TU-USUARIO/ . Brújula crea dentro una carpeta «Brujula».",
            &current,
            "Siguiente",
            2048,
            move |url| match webdav::parse_base(&url) {
                Ok(url) => this.sync_dav_user(url.to_string()),
                Err(why) => dialogs::notice(&this.window, "Esa dirección no sirve", &why),
            },
        );
    }

    fn sync_dav_user(self: &Rc<Self>, url: String) {
        let current = self.settings.borrow().sync.webdav_user.clone();
        let this = self.clone();
        dialogs::ask_text(
            &self.window,
            "Usuario del servidor",
            "Tu usuario en el servidor.",
            &current,
            "Siguiente",
            256,
            move |user| {
                let user = user.trim().to_owned();
                if webdav::valid_user(&user) {
                    this.sync_dav_password(url.clone(), user);
                } else {
                    dialogs::notice(
                        &this.window,
                        "Ese usuario no sirve",
                        "No puede estar vacío ni llevar «:».",
                    );
                }
            },
        );
    }

    fn sync_dav_password(self: &Rc<Self>, url: String, user: String) {
        let this = self.clone();
        dialogs::ask_secret(
            &self.window,
            "Contraseña de aplicación",
            "Créala en tu servidor (en Nextcloud: Ajustes → Seguridad) y no uses la de tu cuenta: así la puedes retirar sola. Se guarda en el llavero del sistema.",
            "Conectar",
            move |typed| {
                let Some(password) = crate::keyring::clean_key(&typed) else {
                    dialogs::notice(
                        &this.window,
                        "Esa contraseña no sirve",
                        "Una contraseña de aplicación son letras, números y guiones, sin espacios.",
                    );
                    return;
                };
                this.sync_dav_connect(url.clone(), user.clone(), password);
            },
        );
    }

    /// Makes the folder and lists it before anything is saved, so a mistake shows at once.
    fn sync_dav_connect(self: &Rc<Self>, url: String, user: String, password: Zeroizing<String>) {
        self.set_sync_status("Conectando con el servidor…");
        let target = Target::Dav {
            url: url.clone(),
            user: user.clone(),
            password: password.clone(),
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            if let Err(why) = try_target(target).await {
                this.set_sync_status("");
                dialogs::notice(&this.window, "No se pudo conectar con el servidor", &why);
                return;
            }
            if crate::keyring::store_webdav_password(&password)
                .await
                .is_err()
            {
                dialogs::notice(
                    &this.window,
                    "La contraseña no se guardó en el llavero",
                    "Brújula sincroniza mientras esté abierta, pero tendrás que configurar el servidor otra vez al abrirla.",
                );
            }
            *this.sync_keys.dav_password.borrow_mut() = Some(password);
            this.sync_keys.dav_asked.set(true);
            this.use_sync_place(|sync| {
                sync.webdav = url;
                sync.webdav_user = user;
            });
        });
    }

    /// Syncs from now on with what `set` writes, in place of whatever was used before.
    fn use_sync_place(self: &Rc<Self>, set: impl FnOnce(&mut brujula_core::settings::Sync)) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.sync.forget_places();
            set(&mut settings.sync);
            settings.sync.enabled = true;
        }
        self.save_settings();
        self.sync_busy.set(false);
        self.sync_round();
        self.refresh_settings_pages();
    }

    /// Asks rclone which remotes it has, and which of them and what folder to use.
    fn sync_rclone_setup(self: &Rc<Self>) {
        self.set_sync_status("Preguntando a rclone…");
        let this = self.clone();
        glib::spawn_future_local(async move {
            let remotes = gio::spawn_blocking(|| rclone::list_remotes(RCLONE))
                .await
                .unwrap_or_else(|_| Err(String::new()));
            this.set_sync_status("");
            match remotes {
                Err(why) => dialogs::notice(&this.window, "No se pudo usar rclone", &why),
                Ok(remotes) if remotes.is_empty() => dialogs::notice(
                    &this.window,
                    "rclone no tiene ningún remoto",
                    "Crea uno con «rclone config» en una terminal y vuelve aquí.",
                ),
                Ok(remotes) => this.sync_rclone_ask(&remotes),
            }
        });
    }

    fn sync_rclone_ask(self: &Rc<Self>, remotes: &[String]) {
        let mut current = self.settings.borrow().sync.rclone.clone();
        if current.is_empty() {
            current.clone_from(&remotes[0]);
        }
        let this = self.clone();
        dialogs::ask_text(
            &self.window,
            "Remoto de rclone",
            &format!(
                "El remoto y, detrás, la carpeta donde Brújula crea «Brujula», como nube:Copias. Configurados en rclone: {}",
                remotes.join("  ")
            ),
            &current,
            "Conectar",
            512,
            move |typed| match rclone::parse_remote(&typed) {
                Ok(remote) => this.sync_rclone_connect(remote),
                Err(why) => dialogs::notice(&this.window, "Ese remoto no sirve", &why),
            },
        );
    }

    /// Makes the folder and lists it before anything is saved, so a mistake shows at once.
    fn sync_rclone_connect(self: &Rc<Self>, remote: String) {
        self.set_sync_status("Conectando con rclone…");
        let this = self.clone();
        glib::spawn_future_local(async move {
            if let Err(why) = try_target(Target::Rclone(remote.clone())).await {
                this.set_sync_status("");
                dialogs::notice(&this.window, "No se pudo usar ese remoto", &why);
                return;
            }
            this.use_sync_place(|sync| sync.rclone = remote);
        });
    }

    fn sync_rclone_forget(self: &Rc<Self>) {
        self.settings.borrow_mut().sync.rclone.clear();
        self.save_settings();
        self.set_sync_status("");
        self.refresh_settings_pages();
        self.sync_round();
    }

    fn sync_dav_forget(self: &Rc<Self>) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.sync.webdav.clear();
            settings.sync.webdav_user.clear();
        }
        self.save_settings();
        self.sync_dav_drop_password();
        self.set_sync_status("");
        self.refresh_settings_pages();
        self.sync_round();
    }

    /// A server that is no longer used leaves no password behind.
    fn sync_dav_drop_password(&self) {
        *self.sync_keys.dav_password.borrow_mut() = None;
        self.sync_keys.dav_asked.set(false);
        glib::spawn_future_local(async {
            let _ = crate::keyring::clear_webdav_password().await;
        });
    }

    /// Syncs through `path` from now on, in place of any account.
    fn use_sync_folder(self: &Rc<Self>, path: &str) {
        if !cloud::valid_folder(path) || !std::path::Path::new(path).is_dir() {
            return;
        }
        self.use_sync_place(|sync| sync.folder = path.to_owned());
    }

    /// Draws the preferences page again if it is open, so it shows what changed under it.
    fn refresh_settings_pages(&self) {
        let views: Vec<WebView> = self.views.borrow().values().cloned().collect();
        for v in views {
            if v.uri().as_deref() == Some(prefs::SETTINGS_URI) {
                // The page starts at the top again: put it back on the section being edited.
                *self.pending_section.borrow_mut() = Some("sync".to_owned());
                self.render_settings(&v);
            }
        }
    }

    /// What the preferences page shows about the accounts and the last round.
    pub(super) fn extras(&self) -> prefs::Extras {
        let home = home();
        let (history, history_total) = self.history_view();
        let (update_status, update_version) = self.update_view();
        let (drm_browsers, drm_summary) = self.drm_view();
        prefs::Extras {
            drm_browsers,
            drm_summary,
            ai: self.ai_view(),
            update_status,
            update_version,
            history,
            history_total,
            vault: self.vault_view(),
            import: self.import_view(),
            profiles: self.profile_rows(),
            profile: paths::profile().to_owned(),
            notifications: self.notifier.rows(),
            essentials: self
                .essentials
                .borrow()
                .items()
                .iter()
                .map(|e| (e.id, e.name.clone(), e.url.clone()))
                .collect(),
            webapps: crate::webapp::registry()
                .items()
                .iter()
                .map(|a| (a.id.clone(), a.name.clone(), a.url.clone()))
                .collect(),
            folders: offered_folders(),
            accounts: accounts()
                .iter()
                .map(|a| (a.id.clone(), a.label(), mounted(&a.mount_dir(&home))))
                .collect(),
            status: self.sync_status.borrow().clone(),
            sync_key: self.sync_keys.key.borrow().is_some(),
            extensions: self.ext_view_list(),
            routes: self.route_rules(),
            boosts: self
                .boosts
                .borrow()
                .items()
                .iter()
                .map(|b| prefs::BoostView {
                    host: b.host.clone(),
                    dark: b.dark,
                    css: b.css.clone(),
                    font: b.font.clone(),
                    bg: b.bg.clone(),
                    fg: b.fg.clone(),
                    hidden: b.hidden.clone(),
                })
                .collect(),
            archived: self
                .archive
                .borrow()
                .items()
                .iter()
                .map(|e| (e.url.clone(), e.title.clone()))
                .collect(),
        }
    }

    /// Makes this device's id and name if it has none yet. Returns whether anything changed.
    fn ensure_device(&self) -> bool {
        let name: String = glib::host_name().chars().take(40).collect();
        let mut settings = self.settings.borrow_mut();
        let sync = &mut settings.sync;
        let mut changed = false;
        if !sync::valid_device_id(&sync.device_id) {
            sync.device_id = format!(
                "{:08x}{:08x}{:08x}",
                glib::random_int(),
                glib::random_int(),
                glib::random_int()
            );
            changed = true;
        }
        if sync.device_name != name {
            sync.device_name = name;
            changed = true;
        }
        changed
    }

    /// Runs a round now and then every few seconds while the window lives.
    pub(super) fn start_sync(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        glib::timeout_add_seconds_local(ROUND_SECONDS, move || match this.upgrade() {
            Some(b) => {
                b.sync_round();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        self.sync_round();
    }

    fn set_sync_status(&self, text: &str) {
        *self.sync_status.borrow_mut() = text.to_owned();
        let view = self
            .views
            .borrow()
            .values()
            .find(|v| v.uri().as_deref() == Some(prefs::SETTINGS_URI))
            .cloned();
        if let Some(view) = view {
            self.push_sync_status(&view);
        }
    }

    /// Writes the status into the preferences page, if that is what `view` shows. A round can
    /// end before the page has loaded, so this also runs when a page finishes loading.
    pub(super) fn push_sync_status(&self, view: &WebView) {
        if view.uri().as_deref() != Some(prefs::SETTINGS_URI) {
            return;
        }
        let quoted = serde_json::to_string(&*self.sync_status.borrow())
            .unwrap_or_else(|_| "\"\"".to_owned());
        let script = format!(
            "{{const e=document.getElementById('sync-status');if(e)e.textContent={quoted}}}"
        );
        view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
    }

    /// Draws the new-tab pages again, so they show what other devices have open.
    pub(super) fn refresh_newtabs(&self) {
        let views: Vec<WebView> = self.views.borrow().values().cloned().collect();
        for v in views {
            if v.uri().as_deref() == Some(newtab::NEWTAB_URI) {
                self.render_newtab(&v, false);
            }
        }
    }

    /// Where the data is exchanged, or what to tell the user when there is nowhere.
    fn sync_target(&self, cfg: &brujula_core::settings::Sync) -> Result<Target, String> {
        if !cfg.webdav.is_empty() {
            let Some(password) = self.sync_keys.dav_password.borrow().clone() else {
                return Err(
                    "Falta la contraseña del servidor WebDAV: vuelve a configurarlo.".to_owned(),
                );
            };
            return Ok(Target::Dav {
                url: cfg.webdav.clone(),
                user: cfg.webdav_user.clone(),
                password,
            });
        }
        if !cfg.rclone.is_empty() {
            return Ok(Target::Rclone(cfg.rclone.clone()));
        }
        if !cfg.has_place() {
            return Err(
                "Elige una cuenta de la nube, una carpeta, un servidor o un remoto de rclone."
                    .to_owned(),
            );
        }
        if cfg.folder.is_empty() {
            let Some(account) = accounts().into_iter().find(|a| a.id == cfg.account) else {
                return Err("Esa cuenta ya no está en Ajustes.".to_owned());
            };
            let dir = account.mount_dir(&home());
            if !mounted(&dir) {
                return Err(format!(
                    "«{}» no está conectada. Conéctala en Ajustes.",
                    account.label()
                ));
            }
            return Ok(Target::Folder(dir));
        }
        // A folder the user picked: the client that keeps it in sync is theirs, so there is no
        // mount to check, only that the folder is still there.
        let dir = std::path::PathBuf::from(&cfg.folder);
        if !cloud::valid_folder(&cfg.folder) || !dir.is_dir() {
            return Err("La carpeta elegida ya no existe.".to_owned());
        }
        Ok(Target::Folder(dir))
    }

    /// One round: write this device's files that changed, read the others and merge them.
    pub(super) fn sync_round(self: &Rc<Self>) {
        if self.sync_busy.get() || self.restoring.get() {
            return;
        }
        // Another account, folder or remote took the server's place.
        if self.settings.borrow().sync.webdav.is_empty()
            && self.sync_keys.dav_password.borrow().is_some()
        {
            self.sync_dav_drop_password();
        }
        if !self.settings.borrow().sync.enabled {
            self.set_sync_status("");
            if !self.sync_others.borrow().is_empty() {
                self.sync_others.borrow_mut().clear();
                self.refresh_newtabs();
            }
            return;
        }
        if self.ensure_device() {
            self.save_settings();
        }
        let cfg = self.settings.borrow().sync.clone();
        if !(cfg.bookmarks || cfg.spaces || cfg.tabs || cfg.history || cfg.passwords) {
            self.set_sync_status("Elige qué sincronizar.");
            return;
        }
        // Somewhere else than last time: what was read and written there says nothing about
        // here, and everything has to be written again.
        let place = [
            &cfg.account,
            &cfg.folder,
            &cfg.webdav,
            &cfg.webdav_user,
            &cfg.rclone,
        ]
        .map(String::as_str)
        .join("\n");
        if self.sync_keys.place.replace(place.clone()) != place {
            self.sync_keys.sent.borrow_mut().clear();
            self.sync_keys.text.borrow_mut().clear();
            *self.sync_keys.peers.borrow_mut() = Peers::default();
        }
        if !cfg.webdav.is_empty()
            && self.sync_keys.dav_password.borrow().is_none()
            && !self.sync_keys.dav_asked.replace(true)
        {
            self.sync_dav_lookup();
            return;
        }
        let target = match self.sync_target(&cfg) {
            Ok(target) => target,
            Err(why) => {
                self.set_sync_status(&why);
                return;
            }
        };
        let Some(key) = self.sync_keys.key.borrow().clone() else {
            self.sync_without_key();
            return;
        };
        let share = cfg.share();
        // Passwords move only while the vault is open: a round never asks for the master
        // password, and a locked vault neither sends nor takes anything.
        let vault_open = self.vault_cell().borrow().is_some();
        let vault = self.vault_cell().borrow();
        let snap = Snapshot::capture(
            &cfg.device_id,
            &cfg.device_name,
            brujula_core::bookmarks::now_ms(),
            share,
            Local {
                bookmarks: &self.bookmarks.borrow(),
                spaces: &self.spaces.borrow(),
                folders: &self.folders.borrow(),
                model: &self.model.borrow(),
                history: &self.history.borrow(),
                vault: vault.as_ref(),
            },
        );
        drop(vault);
        // What changed since it was last written; nothing is uploaded when nothing did.
        let mut writes: Vec<(Category, Write)> = Vec::new();
        let mut sent: Vec<(Category, Option<[u8; 32]>)> = Vec::new();
        for category in Category::ALL {
            if category == Category::Passwords && share.passwords && !vault_open {
                // Locked: what is in the cloud stays, and nothing empty is written over it.
                continue;
            }
            if share.writes(category) {
                let part = snap.part(category);
                let fingerprint = part.fingerprint();
                if self.sync_keys.sent.borrow().get(&category) != Some(&fingerprint) {
                    writes.push((category, Write::Put(Zeroizing::new(part.to_json()))));
                    sent.push((category, Some(fingerprint)));
                }
            } else {
                writes.push((category, Write::Remove));
                sent.push((category, None));
            }
        }
        let text = self.sync_keys.text.borrow().clone();
        let plain = if cfg.plain_done {
            Plain::Delete
        } else {
            Plain::ReadAndDelete
        };
        let options = RoundOptions {
            plain,
            read_passwords: share.passwords && vault_open,
        };
        drop(snap);
        let mut peers = std::mem::take(&mut *self.sync_keys.peers.borrow_mut());
        self.sync_busy.set(true);
        self.set_sync_status("Sincronizando…");
        let this = self.clone();
        glib::spawn_future_local(async move {
            let id = cfg.device_id.clone();
            let result = gio::spawn_blocking(move || {
                let outcome = run_round(&target, &id, &key, text, &writes, options, &mut peers);
                (peers, outcome)
            })
            .await;
            this.sync_busy.set(false);
            match result {
                Ok((peers, Ok((round, text)))) => {
                    *this.sync_keys.peers.borrow_mut() = peers;
                    *this.sync_keys.text.borrow_mut() = text;
                    for (category, fingerprint) in sent {
                        match fingerprint {
                            Some(f) => this.sync_keys.sent.borrow_mut().insert(category, f),
                            None => this.sync_keys.sent.borrow_mut().remove(&category),
                        };
                    }
                    this.sync_arrived(round);
                }
                Ok((peers, Err(ExchangeError::KeyReplaced))) => {
                    *this.sync_keys.peers.borrow_mut() = peers;
                    this.sync_drop_key();
                    this.set_sync_status(
                        "La frase cambió en otro dispositivo. Escribe la nueva para seguir.",
                    );
                    this.refresh_settings_pages();
                }
                Ok((peers, Err(why))) => {
                    *this.sync_keys.peers.borrow_mut() = peers;
                    this.set_sync_status(&format!("No se pudo sincronizar: {why}"));
                }
                Err(_) => this.set_sync_status("La sincronización falló."),
            }
        });
    }

    /// The app password of the WebDAV server is in the keyring after the first time.
    fn sync_dav_lookup(self: &Rc<Self>) {
        self.sync_busy.set(true);
        self.set_sync_status("Buscando la contraseña del servidor en el llavero…");
        let this = self.clone();
        glib::spawn_future_local(async move {
            let password = crate::keyring::lookup_webdav_password().await;
            this.sync_busy.set(false);
            *this.sync_keys.dav_password.borrow_mut() = password;
            this.sync_round();
        });
    }

    /// No key in this window yet: the keyring may have it, otherwise the user types the phrase.
    fn sync_without_key(self: &Rc<Self>) {
        if self.sync_keys.keyring_asked.replace(true) {
            self.set_sync_status("Escribe la frase de sincronización para empezar.");
            return;
        }
        self.sync_busy.set(true);
        self.set_sync_status("Buscando la clave en el llavero…");
        let this = self.clone();
        glib::spawn_future_local(async move {
            let key = crate::keyring::lookup_sync_key()
                .await
                .and_then(|text| DataKey::import(&text));
            this.sync_busy.set(false);
            if key.is_some() {
                *this.sync_keys.key.borrow_mut() = key;
                this.sync_round();
            } else {
                this.set_sync_status("Escribe la frase de sincronización para empezar.");
            }
            this.refresh_settings_pages();
        });
    }

    /// Forgets the key in this window, and what was read or written with it.
    fn sync_drop_key(&self) {
        *self.sync_keys.key.borrow_mut() = None;
        self.sync_keys.text.borrow_mut().clear();
        self.sync_keys.sent.borrow_mut().clear();
        *self.sync_keys.peers.borrow_mut() = Peers::default();
        self.sync_keys.keyring_asked.set(true);
        glib::spawn_future_local(async {
            let _ = crate::keyring::clear_sync_key().await;
        });
        if !self.sync_others.borrow().is_empty() {
            self.sync_others.borrow_mut().clear();
            self.refresh_newtabs();
        }
    }

    /// Puts a key in this window and in the keyring, and starts syncing with it.
    fn sync_set_key(self: &Rc<Self>, key: DataKey, text: String) {
        let word = key.export();
        *self.sync_keys.key.borrow_mut() = Some(key);
        *self.sync_keys.text.borrow_mut() = text;
        self.sync_keys.sent.borrow_mut().clear();
        *self.sync_keys.peers.borrow_mut() = Peers::default();
        self.sync_keys.keyring_asked.set(true);
        let this = self.clone();
        glib::spawn_future_local(async move {
            if crate::keyring::store_sync_key(&word).await.is_err() {
                dialogs::notice(
                    &this.window,
                    "La clave no se guardó en el llavero",
                    "Brújula sincroniza mientras esté abierta, pero tendrás que escribir la frase otra vez al abrirla.",
                );
            }
        });
        self.sync_busy.set(false);
        self.sync_round();
        self.refresh_settings_pages();
    }

    /// Puts what the other devices wrote into the window.
    fn sync_arrived(self: &Rc<Self>, round: sync::Round) {
        let cfg = self.settings.borrow().sync.clone();
        if !cfg.active() {
            // Switched off while the round ran.
            return;
        }
        let mut others = self.sync_keys.peers.borrow().snapshots();
        let now = brujula_core::bookmarks::now_ms();
        let mut report = sync::Report::default();
        if !cfg.plain_done {
            // The plain files of the versions before sealing were read this once and are gone.
            let share = sync::Share {
                bookmarks: cfg.bookmarks,
                spaces: cfg.spaces,
                tabs: false,
                history: false,
                passwords: false,
            };
            report = self.sync_merge(&round.plain, share, now);
            self.settings.borrow_mut().sync.plain_done = true;
            self.save_settings();
        }
        let more = self.sync_merge(&others, cfg.share(), now);
        report.bookmarks_added += more.bookmarks_added;
        report.bookmarks_removed += more.bookmarks_removed;
        report.spaces_added += more.spaces_added;
        report.folders_added += more.folders_added;
        report.history.added += more.history.added;
        report.history.updated += more.history.updated;
        report.history.removed += more.history.removed;
        report.logins = more.logins;
        let vault_open = self.vault_cell().borrow().is_some();
        if cfg.passwords && vault_open {
            // The vault took them in: they do not stay in memory.
            self.sync_keys.peers.borrow_mut().forget_logins();
            if report.logins.changed() {
                self.save_vault();
                self.redraw_settings();
            }
        }
        // Nobody else needs the passwords of the other devices: wiped as the copies drop.
        for other in &mut others {
            other.logins.clear();
            other.login_removals.clear();
        }
        let marks_changed = report.bookmarks_added + report.bookmarks_removed > 0;
        if marks_changed {
            self.save_bookmarks();
            self.refresh_bookmark_action();
        }
        if report.spaces_added + report.folders_added > 0 {
            self.rebuild_spaces();
            self.rebuild_folder_rows();
            self.list.invalidate_filter();
        }
        if report.history.changed() {
            self.save_history();
            self.history_changed();
        }
        let tabs_changed = cfg.tabs
            && self
                .sync_others
                .borrow()
                .iter()
                .map(|d| &d.tabs)
                .ne(others.iter().map(|d| &d.tabs));
        *self.sync_others.borrow_mut() = others.clone();
        if tabs_changed || marks_changed {
            self.refresh_newtabs();
        }
        let time = glib::DateTime::now_local()
            .ok()
            .and_then(|d| d.format("%H:%M").ok())
            .map(|t| t.to_string())
            .unwrap_or_default();
        let devices = match others.len() {
            0 => "sin otros dispositivos todavía".to_owned(),
            1 => "con 1 dispositivo más".to_owned(),
            n => format!("con {n} dispositivos más"),
        };
        let mut status = format!("Sincronizado a las {time}, {devices}.");
        if cfg.passwords && !vault_open {
            status.push_str(" Las contraseñas se sincronizan cuando desbloquees la bóveda.");
        }
        let (other_key, damaged) = {
            let peers = self.sync_keys.peers.borrow();
            (peers.other_key(), peers.damaged())
        };
        if other_key > 0 {
            status.push_str(
                " Otro dispositivo usa una clave distinta: escribe en él la frase de este.",
            );
        }
        if damaged > 0 {
            status.push_str(&format!(
                " {damaged} archivo(s) de la nube no se pudieron abrir."
            ));
        }
        self.set_sync_status(&status);
    }

    fn sync_merge(&self, snapshots: &[Snapshot], share: sync::Share, now: u64) -> sync::Report {
        let mut vault = self.vault_cell().borrow_mut();
        sync::merge(
            snapshots,
            &self.settings.borrow().sync.device_id,
            share,
            Stores {
                bookmarks: &mut self.bookmarks.borrow_mut(),
                spaces: &mut self.spaces.borrow_mut(),
                folders: &mut self.folders.borrow_mut(),
                history: &mut self.history.borrow_mut(),
                vault: vault.as_mut(),
            },
            now,
        )
    }

    /// One of the `sync.*` changes of the preferences page: the phrase that seals the files.
    pub(super) fn change_sync(self: &Rc<Self>, what: &str) {
        if self.private {
            return;
        }
        match what {
            "phrase" => self.sync_phrase(),
            "change" => self.sync_change_phrase(),
            "rotate" => self.sync_rotate_key(),
            "webdav" => self.sync_dav_setup(),
            "webdav_forget" => self.sync_dav_forget(),
            "rclone" => self.sync_rclone_setup(),
            "rclone_forget" => self.sync_rclone_forget(),
            "forget" => {
                self.sync_drop_key();
                self.set_sync_status("Escribe la frase de sincronización para empezar.");
                self.refresh_settings_pages();
            }
            _ => {}
        }
    }

    /// The phrase of this device: it joins the key the cloud folder has, or makes one.
    fn sync_phrase(self: &Rc<Self>) {
        let cfg = self.settings.borrow().sync.clone();
        let target = match self.sync_target(&cfg) {
            Ok(target) => target,
            Err(why) => {
                dialogs::notice(&self.window, "Elige primero dónde sincronizar", &why);
                return;
            }
        };
        let this = self.clone();
        glib::spawn_future_local(async move {
            let there = target.clone();
            let read = gio::spawn_blocking(move || {
                there
                    .store()
                    .and_then(|store| sync::read_key_file_in(&*store))
            })
            .await;
            match read {
                Ok(Ok(Some(text))) => this.sync_join(&text),
                Ok(Ok(None)) => this.sync_create(target, false),
                Ok(Err(why)) => dialogs::notice(&this.window, "No se pudo leer la nube", &why),
                Err(_) => dialogs::notice(&this.window, "No se pudo leer la nube", ""),
            }
        });
    }

    /// Asks for the phrase of the key file the folder has.
    fn sync_join(self: &Rc<Self>, text: &str) {
        let file = match KeyFile::parse(text) {
            Ok(file) => file,
            Err(e) => {
                dialogs::notice(
                    &self.window,
                    "La nube tiene un archivo de claves raro",
                    &e.to_string(),
                );
                return;
            }
        };
        let text = text.to_owned();
        self.ask_master(
            "Frase de sincronización",
            "Escribe la frase que elegiste en tu primer dispositivo. Se pide una vez en cada equipo.",
            "Frase de sincronización",
            false,
            Box::new(move |b, phrase| {
                let key = file.unlock(phrase).map_err(|e| e.to_string())?;
                b.sync_set_key(key, text.clone());
                Ok(())
            }),
            Box::new(|_| {}),
        );
    }

    /// Asks for a new phrase and makes a new key under it. `replace` is for starting again: the
    /// key that was there, and the files sealed with it, go.
    fn sync_create(self: &Rc<Self>, target: Target, replace: bool) {
        self.ask_master(
            "Crea la frase de sincronización",
            &format!(
                "Cifra todo lo que Brújula sube a tu nube: la nube no puede leerlo. Se pide una vez en cada dispositivo y no se guarda en ningún archivo. Si la olvidas en todos, no se puede recuperar. Mínimo {MIN_PHRASE} caracteres."
            ),
            "Frase de sincronización",
            true,
            Box::new(move |b, phrase| {
                let key = DataKey::generate().map_err(|e| e.to_string())?;
                let text = KeyFile::wrap(&key, phrase).map_err(|e| e.to_string())?;
                // The write can go over the network: it does not hold up the window.
                let (b, target) = (b.clone(), target.clone());
                glib::spawn_future_local(async move {
                    let wrote = text.clone();
                    let result = gio::spawn_blocking(move || {
                        target
                            .store()
                            .and_then(|s| sync::write_key_file_in(&*s, &wrote, replace))
                    })
                    .await;
                    match result {
                        Ok(Ok(())) => b.sync_set_key(key, text),
                        Ok(Err(why)) => {
                            dialogs::notice(&b.window, "No se pudo guardar la frase", &why)
                        }
                        Err(_) => dialogs::notice(&b.window, "No se pudo guardar la frase", ""),
                    }
                });
                Ok(())
            }),
            Box::new(|_| {}),
        );
    }

    /// Another phrase for the same key: nothing in the cloud is sealed again.
    fn sync_change_phrase(self: &Rc<Self>) {
        let Some(key) = self.sync_keys.key.borrow().clone() else {
            return;
        };
        let cfg = self.settings.borrow().sync.clone();
        let target = match self.sync_target(&cfg) {
            Ok(target) => target,
            Err(why) => {
                dialogs::notice(&self.window, "No se pudo cambiar la frase", &why);
                return;
            }
        };
        self.ask_master(
            "Nueva frase de sincronización",
            &format!(
                "Reemplaza a la actual. Los dispositivos que ya la tienen siguen funcionando; los nuevos escribirán esta. Mínimo {MIN_PHRASE} caracteres."
            ),
            "Frase de sincronización",
            true,
            Box::new(move |b, phrase| {
                let text = KeyFile::wrap(&key, phrase).map_err(|e| e.to_string())?;
                let (b, target) = (b.clone(), target.clone());
                glib::spawn_future_local(async move {
                    let wrote = text.clone();
                    let result = gio::spawn_blocking(move || {
                        target
                            .store()
                            .and_then(|s| sync::rewrite_key_file_in(&*s, &wrote))
                    })
                    .await;
                    match result {
                        Ok(Ok(())) => *b.sync_keys.text.borrow_mut() = text,
                        Ok(Err(why)) => {
                            dialogs::notice(&b.window, "No se pudo cambiar la frase", &why)
                        }
                        Err(_) => dialogs::notice(&b.window, "No se pudo cambiar la frase", ""),
                    }
                });
                Ok(())
            }),
            Box::new(|_| {}),
        );
    }

    /// A new key and phrase: the way to put a lost or sold device out, since the old key no
    /// longer opens anything that is written from now on.
    fn sync_rotate_key(self: &Rc<Self>) {
        let cfg = self.settings.borrow().sync.clone();
        let target = match self.sync_target(&cfg) {
            Ok(target) => target,
            Err(why) => {
                dialogs::notice(&self.window, "No se puede empezar de nuevo", &why);
                return;
            }
        };
        let this = self.clone();
        dialogs::ask(
            &self.window,
            "¿Empezar de nuevo con una frase nueva?",
            "Se borran de la nube los archivos cifrados de todos tus dispositivos y cada uno tendrá que escribir la frase nueva. Úsalo si perdiste un dispositivo. Lo que hay en cada equipo no se toca.",
            &[
                dialogs::Choice::plain("cancel", "Cancelar"),
                dialogs::Choice::destructive("again", "Empezar de nuevo"),
            ],
            "cancel",
            "cancel",
            move |choice| {
                if choice == "again" {
                    this.sync_create(target.clone(), true);
                }
            },
        );
    }
}

/// What a round does besides writing this device's files.
struct RoundOptions {
    plain: Plain,
    /// Whether the files of the other devices' passwords are read: only with the vault open.
    read_passwords: bool,
}

/// One round in a thread of its own: the key file is checked, this device's files are written
/// and the other devices' read. Gives back the key file as the folder holds it now.
fn run_round(
    target: &Target,
    id: &str,
    key: &DataKey,
    mut text: String,
    writes: &[(Category, Write)],
    options: RoundOptions,
    peers: &mut Peers,
) -> Result<(sync::Round, String), ExchangeError> {
    let store = target.store().map_err(ExchangeError::Failed)?;
    if text.is_empty() {
        // The key came from the keyring: the folder has to have the key file for the other
        // devices to join, and has to be about this key.
        match sync::read_key_file_in(&*store).map_err(ExchangeError::Failed)? {
            Some(there) => {
                let same = KeyFile::parse(&there).is_ok_and(|file| file.id() == key.id());
                if !same {
                    return Err(ExchangeError::KeyReplaced);
                }
                text = there;
            }
            None => {
                return Err(ExchangeError::Failed(
                    "falta el archivo de claves en la nube: crea la frase otra vez".to_owned(),
                ))
            }
        }
    }
    let own = Own {
        id,
        key,
        key_file: &text,
        writes,
        plain: options.plain,
        read_passwords: options.read_passwords,
    };
    let round = sync::exchange_in(&*store, &own, peers)?;
    if let Some(new) = &round.key_file {
        text.clone_from(new);
    }
    Ok((round, text))
}

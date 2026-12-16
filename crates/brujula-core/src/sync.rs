//! Syncing through a folder in one of the user's cloud drives, sealed end to end.
//!
//! Every device writes files of its own (`<device id>.<category>.brjs`) and only reads the
//! others', so two devices never write the same file and there is nothing to lock or to
//! conflict. A file is one part of a [`Snapshot`] (the bookmarks, spaces and folders; the open
//! tabs; the history), sealed under the user's data key (see `synckey`): the cloud holds
//! nothing it can read, and a file that was changed, cut or moved does not open. The data key
//! is in the same folder, wrapped under the user's sync phrase (`keys.json`).
//!
//! This module builds a snapshot, reads one back safely (even sealed, a file is limited and
//! cleaned: a device of the user could be an old or a broken one), merges what other devices
//! say into the local data, and moves the files.
//!
//! The merge only adds or removes what other devices clearly added or removed; it never rewrites
//! the local layout. Bookmarks use the time they were saved and removed; spaces and folders are
//! matched by name; the history is joined by page, and what was forgotten on one device is
//! forgotten on the others; open tabs of other devices are only listed, never opened by
//! themselves.
//!
//! Before the files were sealed, a device wrote one plain `<device id>.json`. Those are read at
//! most once, when sealing starts, and deleted: nothing of the user stays readable in the cloud.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::bookmarks::{Bookmarks, Removal};
use crate::folders::{Folders, Rule};
use crate::history::{Cleared, Forgotten, History, Merged, Visit};
use crate::spaces::Spaces;
use crate::synckey::{DataKey, KeyFile, OpenError, KEY_FILE, MAX_KEY_FILE_BYTES};
use crate::tabs::TabModel;
use crate::vault::{origin_of, LoginMerge, LoginRemoval, SyncLogin, Vault};

pub const VERSION: u32 = 2;
/// A file bigger than this is not read.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// A plain file of an older version bigger than this is not read.
const MAX_PLAIN_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DEVICES: usize = 20;
const MAX_TABS: usize = 300;
const MAX_BOOKMARKS: usize = 5000;
const MAX_HISTORY: usize = crate::history::MAX_ENTRIES;
const MAX_FORGOTTEN: usize = 2000;
const MAX_CLEARED: usize = 100;
const MAX_LOGINS: usize = 10_000;
const MAX_LOGIN_REMOVALS: usize = 2000;
const MAX_SECRET: usize = 1024;
const MAX_URL: usize = 2048;
const MAX_TEXT: usize = 200;
/// How far back the history is shared: what was visited before stays on the device it was
/// visited on.
pub const HISTORY_WINDOW_MS: u64 = 90 * 24 * 3600 * 1000;
/// Ending of a sealed file.
const SEALED: &str = "brjs";

/// The kinds of file a device writes. Each has its own because they change at their own pace:
/// the tabs at every page, the bookmarks almost never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Bookmarks (and the ones removed), spaces and folders.
    Library,
    /// The open tabs.
    Tabs,
    /// The pages visited, and what was forgotten.
    History,
    /// The saved logins of the vault (and the ones removed). Sealed twice over: the vault's
    /// own passwords are plain text only inside this file's seal.
    Passwords,
}

impl Category {
    pub const ALL: [Self; 4] = [Self::Library, Self::Tabs, Self::History, Self::Passwords];

    /// Part of the file name, and bound to what the file seals.
    pub fn name(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Tabs => "tabs",
            Self::History => "history",
            Self::Passwords => "passwords",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBookmark {
    pub url: String,
    pub title: String,
    pub added: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSpace {
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncFolder {
    /// Name of the space it lives in.
    pub space: String,
    pub name: String,
    #[serde(default)]
    pub rule: Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncTab {
    pub url: String,
    pub title: String,
    /// Names, not ids: ids mean nothing on another device.
    pub space: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub pinned: bool,
}

/// What one device says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub version: u32,
    pub device_id: String,
    pub device_name: String,
    /// When it was written, in milliseconds since 1970.
    pub updated: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<SyncBookmark>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<Removal>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<SyncSpace>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<SyncFolder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<SyncTab>,
    /// The pages visited in the last [`HISTORY_WINDOW_MS`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Visit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forgotten: Vec<Forgotten>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<Cleared>,
    /// The saved logins, only when the user chose to sync passwords and the vault was open.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<SyncLogin>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub login_removals: Vec<LoginRemoval>,
}

/// What a device chose to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub bookmarks: bool,
    pub spaces: bool,
    pub tabs: bool,
    pub history: bool,
    pub passwords: bool,
}

impl Share {
    /// Whether this device writes a file of `category`.
    pub fn writes(&self, category: Category) -> bool {
        match category {
            Category::Library => self.bookmarks || self.spaces,
            Category::Tabs => self.tabs,
            Category::History => self.history,
            Category::Passwords => self.passwords,
        }
    }
}

/// The local data a snapshot is taken from.
#[derive(Clone, Copy)]
pub struct Local<'a> {
    pub bookmarks: &'a Bookmarks,
    pub spaces: &'a Spaces,
    pub folders: &'a Folders,
    pub model: &'a TabModel,
    pub history: &'a History,
    /// The vault, only when it is open: a locked vault shares nothing.
    pub vault: Option<&'a Vault>,
}

/// The local data a merge writes to.
pub struct Stores<'a> {
    pub bookmarks: &'a mut Bookmarks,
    pub spaces: &'a mut Spaces,
    pub folders: &'a mut Folders,
    pub history: &'a mut History,
    /// The vault, only when it is open: a locked vault takes nothing in.
    pub vault: Option<&'a mut Vault>,
}

fn text(t: &str) -> String {
    t.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// A device id names a file, so it is only ever letters and digits.
pub fn valid_device_id(id: &str) -> bool {
    (8..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric())
}

impl Snapshot {
    /// This device's state at `now`, limited to what it shares.
    pub fn capture(
        device_id: &str,
        device_name: &str,
        now: u64,
        share: Share,
        local: Local<'_>,
    ) -> Self {
        let Local {
            bookmarks,
            spaces,
            folders,
            model,
            history,
            vault,
        } = local;
        let space_name = |id: u32| spaces.get(id).map(|s| s.name.clone());
        let mut snap = Self {
            version: VERSION,
            device_id: device_id.to_owned(),
            device_name: text(device_name),
            updated: now,
            ..Self::default()
        };
        if share.bookmarks {
            snap.bookmarks = bookmarks
                .items()
                .iter()
                .map(|b| SyncBookmark {
                    url: b.url.clone(),
                    title: b.title.clone(),
                    added: b.added,
                })
                .collect();
            snap.removed = bookmarks.removals().to_vec();
        }
        if share.spaces {
            snap.spaces = spaces
                .all()
                .iter()
                .map(|s| SyncSpace {
                    name: s.name.clone(),
                    icon: s.icon.clone(),
                })
                .collect();
            snap.folders = folders
                .all()
                .iter()
                .filter_map(|f| {
                    Some(SyncFolder {
                        space: space_name(f.space)?,
                        name: f.name.clone(),
                        rule: f.rule.clone(),
                    })
                })
                .collect();
        }
        if share.tabs {
            snap.tabs = model
                .tabs()
                .iter()
                .filter(|t| t.essential.is_none() && is_web(&t.url))
                .filter_map(|t| {
                    let folder = folders
                        .folder_of(t.folder, t.space, &t.url, &t.title)
                        .and_then(|f| folders.get(f))
                        .map(|f| f.name.clone())
                        .unwrap_or_default();
                    Some(SyncTab {
                        url: t.url.clone(),
                        title: t.title.clone(),
                        space: space_name(t.space)?,
                        folder,
                        pinned: t.pinned,
                    })
                })
                .take(MAX_TABS)
                .collect();
        }
        if share.history {
            snap.history = history
                .items()
                .iter()
                .filter(|v| now.saturating_sub(v.last) < HISTORY_WINDOW_MS)
                .take(MAX_HISTORY)
                .cloned()
                .collect();
            snap.forgotten = history.forgotten().to_vec();
            snap.cleared = history.cleared().to_vec();
        }
        if let Some(vault) = vault.filter(|_| share.passwords) {
            snap.logins = vault.sync_logins();
            snap.login_removals = vault.sync_removals().to_vec();
        }
        snap
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Reads what another device wrote, or `None` if it is not one of ours. Everything in it
    /// is limited and cleaned: only web addresses, short text without control characters.
    pub fn from_json(json: &str) -> Option<Self> {
        let mut s: Self = serde_json::from_str(json).ok()?;
        if s.version == 0 || s.version > VERSION || !valid_device_id(&s.device_id) {
            return None;
        }
        s.device_name = text(&s.device_name);
        if s.device_name.is_empty() {
            s.device_name = "Otro dispositivo".to_owned();
        }
        s.bookmarks.retain(|b| is_web(&b.url));
        s.bookmarks.truncate(MAX_BOOKMARKS);
        for b in &mut s.bookmarks {
            b.title = text(&b.title);
        }
        s.removed.retain(|r| is_web(&r.url));
        s.removed.truncate(MAX_BOOKMARKS);
        s.spaces.truncate(12);
        for sp in &mut s.spaces {
            sp.name = text(&sp.name);
            sp.icon = crate::icons::clean(&sp.icon);
        }
        s.spaces.retain(|sp| !sp.name.is_empty());
        s.folders.truncate(40);
        for f in &mut s.folders {
            f.space = text(&f.space);
            f.name = text(&f.name);
            f.rule = Rule::from_form(f.rule.parts().0, f.rule.parts().1);
        }
        s.folders
            .retain(|f| !f.name.is_empty() && !f.space.is_empty());
        s.tabs.retain(|t| is_web(&t.url));
        s.tabs.truncate(MAX_TABS);
        for t in &mut s.tabs {
            t.title = text(&t.title);
            t.space = text(&t.space);
            t.folder = text(&t.folder);
        }
        s.history
            .retain(|v| is_web(&v.url) && v.url.len() <= MAX_URL);
        s.history.truncate(MAX_HISTORY);
        for v in &mut s.history {
            v.title = text(&v.title);
        }
        // The history checks these again when it takes them in.
        s.forgotten.truncate(MAX_FORGOTTEN);
        s.cleared.truncate(MAX_CLEARED);
        // The vault checks these again when it takes them in.
        s.logins.retain(|l| {
            origin_of(&l.origin).is_some_and(|o| o == l.origin)
                && !l.password.is_empty()
                && l.password.len() <= MAX_SECRET
                && l.username.len() <= MAX_SECRET
                && l.totp.len() <= MAX_SECRET
        });
        s.logins.truncate(MAX_LOGINS);
        s.login_removals.truncate(MAX_LOGIN_REMOVALS);
        Some(s)
    }

    /// What goes in this device's file of `category`: who and when, and that kind of data only.
    pub fn part(&self, category: Category) -> Self {
        let mut part = Self {
            version: self.version,
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            updated: self.updated,
            ..Self::default()
        };
        part.take(category, self.clone());
        part
    }

    /// Takes from `part` what a file of `category` may say, and nothing else.
    fn take(&mut self, category: Category, part: Self) {
        match category {
            Category::Library => {
                self.bookmarks = part.bookmarks;
                self.removed = part.removed;
                self.spaces = part.spaces;
                self.folders = part.folders;
            }
            Category::Tabs => self.tabs = part.tabs,
            Category::History => {
                self.history = part.history;
                self.forgotten = part.forgotten;
                self.cleared = part.cleared;
            }
            Category::Passwords => {
                self.logins = part.logins;
                self.login_removals = part.login_removals;
            }
        }
    }

    /// The same for the same content whenever it was written, so a device knows whether its
    /// file has to be written again without keeping a copy of it.
    pub fn fingerprint(&self) -> [u8; 32] {
        let timeless = Self {
            updated: 0,
            ..self.clone()
        };
        // The text holds passwords when they are shared.
        let json = Zeroizing::new(timeless.to_json());
        Sha256::digest(json.as_bytes()).into()
    }
}

/// What a merge changed here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub bookmarks_added: usize,
    pub bookmarks_removed: usize,
    pub spaces_added: usize,
    pub folders_added: usize,
    pub history: Merged,
    pub logins: LoginMerge,
}

impl Report {
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Brings what the other devices say into the local data.
pub fn merge(
    remotes: &[Snapshot],
    own_id: &str,
    share: Share,
    stores: Stores<'_>,
    now: u64,
) -> Report {
    let Stores {
        bookmarks,
        spaces,
        folders,
        history,
        mut vault,
    } = stores;
    let mut report = Report::default();
    let others = remotes
        .iter()
        .filter(|r| r.device_id != own_id)
        .take(MAX_DEVICES);
    for r in others {
        if share.bookmarks {
            for b in &r.bookmarks {
                // Removed here after it was saved there: it stays removed.
                if bookmarks.removed_at(&b.url).is_some_and(|at| at >= b.added) {
                    continue;
                }
                if bookmarks.insert_synced(&b.url, &b.title, b.added) {
                    report.bookmarks_added += 1;
                }
            }
            for rem in &r.removed {
                // Saved here before it was removed there: it goes.
                if bookmarks.added_at(&rem.url).is_some_and(|at| at < rem.at)
                    && bookmarks.remove_at(&rem.url, rem.at)
                {
                    report.bookmarks_removed += 1;
                }
            }
        }
        if share.spaces {
            for sp in &r.spaces {
                if spaces.all().iter().any(|l| same_name(&l.name, &sp.name)) {
                    continue;
                }
                if let Some(id) = spaces.add(&sp.name) {
                    let name = spaces.get(id).map(|s| s.name.clone()).unwrap_or_default();
                    spaces.rename(id, &name, &sp.icon);
                    report.spaces_added += 1;
                }
            }
            for f in &r.folders {
                let Some(space) = spaces
                    .all()
                    .iter()
                    .find(|l| same_name(&l.name, &f.space))
                    .map(|l| l.id)
                else {
                    continue;
                };
                if folders.in_space(space).any(|l| same_name(&l.name, &f.name)) {
                    continue;
                }
                if folders.add(space, &f.name, f.rule.clone()).is_some() {
                    report.folders_added += 1;
                }
            }
        }
        if share.history {
            let merged = history.merge_synced(&r.history, &r.forgotten, &r.cleared, now);
            report.history.added += merged.added;
            report.history.updated += merged.updated;
            report.history.removed += merged.removed;
        }
        if share.passwords {
            if let Some(vault) = vault.as_deref_mut() {
                let merged = vault.merge_synced(&r.logins, &r.login_removals, now);
                report.logins.added += merged.added;
                report.logins.updated += merged.updated;
                report.logins.removed += merged.removed;
            }
        }
    }
    report
}

/// Name of the folder inside the cloud account.
pub const FOLDER: &str = "Brujula";

/// What the size and the date of a file were when it was read: a file that still has both is
/// not read again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone)]
enum Seen {
    Opened(Box<Snapshot>),
    /// Opened and taken into the vault: the passwords are not kept in memory any longer.
    Merged,
    OtherKey,
    Damaged,
}

/// The files of the other devices as they were last read. It lives from round to round, so a
/// round only reads the files that changed.
#[derive(Debug, Default)]
pub struct Peers {
    files: HashMap<(String, Category), (Stamp, Seen)>,
}

impl Peers {
    /// What each of the other devices says, the one that wrote last first.
    pub fn snapshots(&self) -> Vec<Snapshot> {
        let mut by_device: HashMap<&str, Snapshot> = HashMap::new();
        for ((id, category), (_, seen)) in &self.files {
            let Seen::Opened(part) = seen else { continue };
            let whole = by_device.entry(id.as_str()).or_insert_with(|| Snapshot {
                version: VERSION,
                device_id: id.clone(),
                ..Snapshot::default()
            });
            if part.updated >= whole.updated {
                whole.updated = part.updated;
                whole.device_name.clone_from(&part.device_name);
            }
            whole.take(*category, (**part).clone());
        }
        let mut found: Vec<Snapshot> = by_device.into_values().collect();
        found.sort_by(|a, b| {
            b.updated
                .cmp(&a.updated)
                .then_with(|| a.device_id.cmp(&b.device_id))
        });
        found.truncate(MAX_DEVICES);
        found
    }

    /// Wipes the logins of the other devices from memory once the vault took them in, keeping
    /// that the file was read: it is read again only when it changes, or when the vault was
    /// locked in between.
    pub fn forget_logins(&mut self) {
        for ((_, category), (_, seen)) in &mut self.files {
            if *category == Category::Passwords && matches!(seen, Seen::Opened(_)) {
                *seen = Seen::Merged;
            }
        }
    }

    /// Files sealed under another key: their devices have not typed the new phrase yet.
    pub fn other_key(&self) -> usize {
        self.count(|s| matches!(s, Seen::OtherKey))
    }

    /// Files that do not open: changed, cut or out of place.
    pub fn damaged(&self) -> usize {
        self.count(|s| matches!(s, Seen::Damaged))
    }

    fn count(&self, which: impl Fn(&Seen) -> bool) -> usize {
        self.files.values().filter(|(_, s)| which(s)).count()
    }
}

/// What to do with this device's file of a category.
#[derive(Clone)]
pub enum Write {
    /// It is as it should be.
    Keep,
    /// Seal and write this text, wiped from memory afterwards (it may hold passwords).
    Put(Zeroizing<String>),
    /// The category is no longer shared: the file goes.
    Remove,
}

impl std::fmt::Debug for Write {
    /// Never the text.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Keep => f.write_str("Keep"),
            Self::Put(text) => write!(f, "Put({} bytes)", text.len()),
            Self::Remove => f.write_str("Remove"),
        }
    }
}

/// What to do with the plain files that versions before sealing wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plain {
    /// Read the ones of the other devices one last time, then delete them all.
    ReadAndDelete,
    /// Delete them unread.
    Delete,
}

/// This device's side of a round.
pub struct Own<'a> {
    pub id: &'a str,
    pub key: &'a DataKey,
    /// The key file as this device last saw it; written back if the folder lost it.
    pub key_file: &'a str,
    pub writes: &'a [(Category, Write)],
    pub plain: Plain,
    /// Whether the files of the other devices' passwords are read: only with the vault open.
    pub read_passwords: bool,
}

/// What a round found.
#[derive(Debug, Default)]
pub struct Round {
    /// Whether a file of another device is new, changed or gone since the round before.
    pub changed: bool,
    /// Plain files of other devices, read because [`Plain::ReadAndDelete`] asked.
    pub plain: Vec<Snapshot>,
    /// Plain files deleted.
    pub plain_deleted: usize,
    /// The key file of the folder, when it is not the text this device had (the same key under
    /// another phrase).
    pub key_file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeError {
    /// The folder now holds another data key: the phrase was changed on another device.
    KeyReplaced,
    /// Anything else, in words for the user.
    Failed(String),
}

impl std::fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeyReplaced => {
                f.write_str("la frase de sincronización cambió en otro dispositivo")
            }
            Self::Failed(why) => f.write_str(why),
        }
    }
}

fn failed(what: &str, e: &std::io::Error) -> ExchangeError {
    ExchangeError::Failed(format!("{what}: {e}"))
}

/// `<account folder>/Brujula`, which must be a real folder. The account folder must already
/// exist (it is the mount), and is never created here.
fn shared_dir(account_dir: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    if !std::fs::metadata(account_dir).is_ok_and(|m| m.is_dir()) {
        return Err("la carpeta de la nube no existe".to_owned());
    }
    let dir = account_dir.join(FOLDER);
    match std::fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() => Ok(Some(dir)),
        Ok(_) => Err(format!("«{FOLDER}» no es una carpeta")),
        Err(_) if create => std::fs::create_dir(&dir)
            .map(|()| Some(dir))
            .map_err(|e| format!("no se pudo crear «{FOLDER}»: {e}")),
        Err(_) => Ok(None),
    }
}

/// A small regular file as text; `None` when it is not there. Never a link, never a big one.
fn read_small(path: &Path, max: u64) -> Result<Option<String>, String> {
    match std::fs::symlink_metadata(path) {
        Err(_) => Ok(None),
        Ok(m) if !m.is_file() || m.len() > max => {
            Err("el archivo de claves de la nube no es válido".to_owned())
        }
        Ok(_) => std::fs::read_to_string(path)
            .map(Some)
            .map_err(|e| format!("no se pudo leer: {e}")),
    }
}

/// The key file of the cloud folder, if there is one: a device that finds one joins with the
/// phrase, one that finds none makes the key.
pub fn read_key_file(account_dir: &Path) -> Result<Option<String>, String> {
    match shared_dir(account_dir, false)? {
        Some(dir) => read_small(&dir.join(KEY_FILE), MAX_KEY_FILE_BYTES),
        None => Ok(None),
    }
}

/// Puts a key file in the cloud folder. Without `replace` it is the first one, and one that is
/// already there stays (another device was faster: join it). With `replace` it takes the place
/// of the one there, and the sealed files of every device go, own ones included: they are under
/// the key that was replaced, and each device writes its own again under the new one.
pub fn write_key_file(account_dir: &Path, text: &str, replace: bool) -> Result<(), String> {
    use std::io::Write as _;
    let dir =
        shared_dir(account_dir, true)?.ok_or_else(|| format!("no se pudo crear «{FOLDER}»"))?;
    let path = dir.join(KEY_FILE);
    let wrote = |e: std::io::Error| format!("no se pudo escribir: {e}");
    if replace {
        let tmp = dir.join(".keys.tmp");
        std::fs::write(&tmp, text).map_err(wrote)?;
        std::fs::rename(&tmp, &path).map_err(wrote)?;
        for entry in std::fs::read_dir(&dir).map_err(wrote)?.flatten() {
            let sealed = entry
                .file_name()
                .to_str()
                .is_some_and(|name| parse_name(name).is_some());
            if sealed && std::fs::symlink_metadata(entry.path()).is_ok_and(|m| m.is_file()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        return Ok(());
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                "otro dispositivo acaba de crear la frase: escríbela aquí".to_owned()
            }
            _ => wrote(e),
        })?;
    file.write_all(text.as_bytes()).map_err(wrote)
}

/// Puts a new text in the place of the key file when it holds the same key (the phrase was
/// changed): nothing else in the folder changes.
pub fn rewrite_key_file(account_dir: &Path, text: &str) -> Result<(), String> {
    let dir =
        shared_dir(account_dir, true)?.ok_or_else(|| format!("no se pudo crear «{FOLDER}»"))?;
    let wrote = |e: std::io::Error| format!("no se pudo escribir: {e}");
    let tmp = dir.join(".keys.tmp");
    std::fs::write(&tmp, text).map_err(wrote)?;
    std::fs::rename(&tmp, dir.join(KEY_FILE)).map_err(wrote)
}

/// `(device id, category)` of a sealed file's name.
fn parse_name(name: &str) -> Option<(&str, Category)> {
    let mut parts = name.split('.');
    let (id, category, ending) = (parts.next()?, parts.next()?, parts.next()?);
    (parts.next().is_none() && ending == SEALED && valid_device_id(id))
        .then(|| Category::from_name(category))
        .flatten()
        .map(|c| (id, c))
}

fn file_name(id: &str, category: Category) -> String {
    format!("{id}.{}.{SEALED}", category.name())
}

/// Checks that the folder still holds the key this device has, puts the key file back if the
/// folder lost it, and says so when it is the same key under a new text.
fn check_key_file(dir: &Path, own: &Own<'_>) -> Result<Option<String>, ExchangeError> {
    let path = dir.join(KEY_FILE);
    let Some(there) = read_small(&path, MAX_KEY_FILE_BYTES).map_err(ExchangeError::Failed)? else {
        if !own.key_file.is_empty() {
            std::fs::write(&path, own.key_file)
                .map_err(|e| failed("no se pudo escribir el archivo de claves", &e))?;
        }
        return Ok(None);
    };
    if there == own.key_file {
        return Ok(None);
    }
    let parsed = KeyFile::parse(&there).map_err(|e| ExchangeError::Failed(e.to_string()))?;
    if parsed.id() != own.key.id() {
        return Err(ExchangeError::KeyReplaced);
    }
    Ok(Some(there))
}

/// The ids that versions before sealing made: three `{:08x}`.
fn is_legacy_id(id: &str) -> bool {
    id.len() == 24
        && id
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Deletes the plain files of the versions before sealing, reading first the ones of the other
/// devices when `own.plain` asks.
fn clear_plain(dir: &Path, own: &Own<'_>, round: &mut Round) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        // Only what the versions before sealing wrote: 24 hexadecimal digits.
        if !is_legacy_id(id) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !valid_device_id(id) || !meta.is_file() {
            continue;
        }
        if own.plain == Plain::ReadAndDelete && id != own.id && meta.len() <= MAX_PLAIN_BYTES {
            let snap = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| Snapshot::from_json(&text))
                .filter(|s| s.device_id == id);
            if let Some(mut snap) = snap {
                // A plain file never carried a history or passwords, and anybody could have
                // written it.
                snap.take(Category::History, Snapshot::default());
                snap.take(Category::Passwords, Snapshot::default());
                round.plain.push(snap);
            }
        }
        if std::fs::remove_file(&path).is_ok() {
            round.plain_deleted += 1;
        }
    }
    round.plain.truncate(MAX_DEVICES);
}

/// One round in `<account folder>/Brujula`: writes this device's files that changed, and reads
/// the files of the other devices that changed since `peers` last saw them.
///
/// Only regular files named `<device id>.<category>.brjs` are read, never links, never big
/// ones, and a file must open under the user's key as that device's file of that category:
/// what is in a cloud folder is not trusted.
pub fn exchange(
    account_dir: &Path,
    own: &Own<'_>,
    peers: &mut Peers,
) -> Result<Round, ExchangeError> {
    if !valid_device_id(own.id) {
        return Err(ExchangeError::Failed("device id".to_owned()));
    }
    let dir = shared_dir(account_dir, true)
        .map_err(ExchangeError::Failed)?
        .ok_or_else(|| ExchangeError::Failed(format!("no se pudo crear «{FOLDER}»")))?;
    let mut round = Round {
        key_file: check_key_file(&dir, own)?,
        ..Round::default()
    };
    for (category, write) in own.writes {
        let path = dir.join(file_name(own.id, *category));
        match write {
            Write::Keep => {}
            Write::Remove => {
                if std::fs::symlink_metadata(&path).is_ok() {
                    std::fs::remove_file(&path).map_err(|e| failed("no se pudo borrar", &e))?;
                }
            }
            Write::Put(text) => {
                let sealed = own
                    .key
                    .seal(own.id, category.name(), text.as_bytes())
                    .map_err(|e| ExchangeError::Failed(e.to_string()))?;
                let tmp = dir.join(format!(".{}.{}.tmp", own.id, category.name()));
                std::fs::write(&tmp, sealed).map_err(|e| failed("no se pudo escribir", &e))?;
                std::fs::rename(&tmp, &path).map_err(|e| failed("no se pudo escribir", &e))?;
            }
        }
    }
    clear_plain(&dir, own, &mut round);

    let entries = std::fs::read_dir(&dir).map_err(|e| failed("no se pudo leer", &e))?;
    let mut present: std::collections::HashSet<(String, Category)> =
        std::collections::HashSet::new();
    for entry in entries.flatten() {
        if present.len() >= MAX_DEVICES * Category::ALL.len() {
            break;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((id, category)) = parse_name(&name) else {
            continue;
        };
        if id == own.id {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let stamp = Stamp {
            len: meta.len(),
            modified: meta.modified().ok(),
        };
        if category == Category::Passwords && !own.read_passwords {
            continue;
        }
        let slot = (id.to_owned(), category);
        present.insert(slot.clone());
        if peers.files.get(&slot).is_some_and(|(s, _)| *s == stamp) {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else {
            continue;
        };
        let seen = match own.key.open(id, category.name(), &bytes) {
            Ok(plain) => std::str::from_utf8(&plain)
                .ok()
                .and_then(Snapshot::from_json)
                .filter(|s| s.device_id == id)
                .map_or(Seen::Damaged, |s| Seen::Opened(Box::new(s.part(category)))),
            Err(OpenError::OtherKey) => Seen::OtherKey,
            Err(OpenError::NotSealed | OpenError::Damaged) => Seen::Damaged,
        };
        peers.files.insert(slot, (stamp, seen));
        round.changed = true;
    }
    let before = peers.files.len();
    peers.files.retain(|slot, _| present.contains(slot));
    round.changed |= peers.files.len() != before;
    Ok(round)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID_A: &str = "aaaaaaaaaaaaaaaa";
    const ID_B: &str = "bbbbbbbbbbbbbbbb";
    const ALL: Share = Share {
        bookmarks: true,
        spaces: true,
        tabs: true,
        history: true,
        passwords: true,
    };
    const DAY: u64 = 24 * 3600 * 1000;
    const NOW: u64 = 400 * DAY;

    fn snap(id: &str) -> Snapshot {
        Snapshot {
            version: VERSION,
            device_id: id.into(),
            device_name: id.into(),
            updated: 1,
            ..Snapshot::default()
        }
    }

    /// The local data of a device.
    #[derive(Default)]
    struct Device {
        b: Bookmarks,
        s: Spaces,
        f: Folders,
        h: History,
        m: TabModel,
        /// An open vault, when the test has one.
        v: Option<Vault>,
    }

    impl Device {
        fn capture(&self, id: &str, share: Share, now: u64) -> Snapshot {
            Snapshot::capture(
                id,
                id,
                now,
                share,
                Local {
                    bookmarks: &self.b,
                    spaces: &self.s,
                    folders: &self.f,
                    model: &self.m,
                    history: &self.h,
                    vault: self.v.as_ref(),
                },
            )
        }

        fn merge(&mut self, remotes: &[Snapshot], share: Share) -> Report {
            merge(
                remotes,
                ID_A,
                share,
                Stores {
                    bookmarks: &mut self.b,
                    spaces: &mut self.s,
                    folders: &mut self.f,
                    history: &mut self.h,
                    vault: self.v.as_mut(),
                },
                NOW,
            )
        }
    }

    fn visit(url: &str, title: &str, visits: u32, last: u64) -> Visit {
        Visit {
            url: url.into(),
            title: title.into(),
            visits,
            last,
        }
    }

    #[test]
    fn a_snapshot_survives_its_own_json() {
        let mut d = Device::default();
        d.b.toggle_at("https://a.com/", "A", 10);
        d.b.toggle_at("https://gone.com/", "G", 11);
        d.b.remove_at("https://gone.com/", 12);
        let work = d.s.add("Trabajo").unwrap();
        d.f.add(work, "Docs", Rule::Site("docs.rs".into())).unwrap();
        d.m.set_current_space(work);
        d.m.open("https://docs.rs/x", None, true);
        d.m.open("brujula://settings", None, false);
        d.h.record("https://docs.rs/x", "Docs", NOW - DAY);
        d.h.forget("https://gone.com/", NOW - DAY);
        let snap = d.capture(ID_A, ALL, NOW);
        assert_eq!(snap.tabs.len(), 1, "only web pages are shared");
        assert_eq!(snap.tabs[0].space, "Trabajo");
        assert_eq!(snap.tabs[0].folder, "Docs");
        assert_eq!(snap.history.len(), 1);
        assert_eq!(snap.forgotten.len(), 1);
        assert_eq!(Snapshot::from_json(&snap.to_json()), Some(snap));
    }

    #[test]
    fn what_is_not_shared_is_not_written() {
        let mut d = Device::default();
        d.b.toggle("https://a.com/", "A");
        d.m.open("https://a.com/", None, true);
        d.h.record("https://a.com/", "A", NOW);
        d.h.forget("https://b.com/", NOW);
        let none = Share {
            bookmarks: false,
            spaces: false,
            tabs: false,
            history: false,
            passwords: false,
        };
        let snap = d.capture(ID_A, none, NOW);
        assert!(snap.bookmarks.is_empty() && snap.tabs.is_empty() && snap.spaces.is_empty());
        assert!(snap.history.is_empty() && snap.forgotten.is_empty() && snap.cleared.is_empty());
        for category in Category::ALL {
            assert!(!none.writes(category));
            assert!(ALL.writes(category));
        }
    }

    #[test]
    fn only_the_last_ninety_days_of_history_are_shared() {
        let mut d = Device::default();
        d.h.record("https://old.example/", "Old", NOW - HISTORY_WINDOW_MS - 1);
        d.h.record("https://new.example/", "New", NOW - HISTORY_WINDOW_MS + DAY);
        let snap = d.capture(ID_A, ALL, NOW);
        assert_eq!(snap.history.len(), 1);
        assert_eq!(snap.history[0].url, "https://new.example/");
    }

    #[test]
    fn a_part_holds_one_kind_of_data_and_the_parts_make_the_whole() {
        let mut d = Device::default();
        d.b.toggle_at("https://a.com/", "A", 10);
        d.m.set_current_space(d.s.current());
        d.m.open("https://t.com/", None, true);
        d.h.record("https://h.com/", "H", NOW);
        let whole = d.capture(ID_A, ALL, NOW);
        let tabs = whole.part(Category::Tabs);
        assert_eq!(tabs.tabs.len(), 1);
        assert!(tabs.bookmarks.is_empty() && tabs.history.is_empty() && tabs.spaces.is_empty());
        assert_eq!((tabs.device_id.as_str(), tabs.updated), (ID_A, NOW));
        assert!(!tabs.to_json().contains("h.com"));
        let history = whole.part(Category::History);
        assert!(history.tabs.is_empty() && history.bookmarks.is_empty());
        assert_eq!(history.history.len(), 1);
        let mut again = whole.part(Category::Library);
        again.take(Category::Tabs, tabs);
        again.take(Category::History, history);
        assert_eq!(again, whole);
    }

    #[test]
    fn the_fingerprint_forgets_when_and_notices_what() {
        let mut d = Device::default();
        d.m.set_current_space(d.s.current());
        d.m.open("https://t.com/", None, true);
        let one = d.capture(ID_A, ALL, 5).part(Category::Tabs);
        let later = d.capture(ID_A, ALL, 99).part(Category::Tabs);
        assert_eq!(one.fingerprint(), later.fingerprint());
        d.m.open("https://u.com/", None, true);
        let other = d.capture(ID_A, ALL, 99).part(Category::Tabs);
        assert_ne!(one.fingerprint(), other.fingerprint());
    }

    #[test]
    fn a_hostile_file_is_cleaned_or_refused() {
        assert!(Snapshot::from_json("garbage").is_none());
        assert!(Snapshot::from_json(r#"{"version":1,"device_id":"../../etc"}"#).is_none());
        assert!(Snapshot::from_json(r#"{"version":9,"device_id":"aaaaaaaaaaaa"}"#).is_none());
        let json = serde_json::json!({
            "version": 1, "device_id": ID_B, "device_name": "x\u{7}\ny",
            "bookmarks": [
                {"url": "javascript:alert(1)", "title": "a", "added": 1},
                {"url": "file:///etc/passwd", "title": "a", "added": 1},
                {"url": "https://ok.com", "title": "t\u{0}itle", "added": 1}
            ],
            "tabs": [{"url": "data:text/html,x", "title": "a", "space": "s"},
                     {"url": "https://t.com", "title": "ok", "space": "s\n1"}],
            "spaces": [{"name": "  ", "icon": ""}, {"name": "Ok", "icon": "<script>"}],
            "folders": [{"space": "Ok", "name": "F", "rule": {"kind": "site", "text": " "}}],
            "history": [
                {"url": "javascript:alert(1)", "title": "a", "visits": 1, "last": 1},
                {"url": format!("https://long.example/{}", "x".repeat(MAX_URL)), "title": "a"},
                {"url": "https://seen.example/", "title": "S\u{0}een", "visits": 2, "last": 7}
            ],
        })
        .to_string();
        let s = Snapshot::from_json(&json).unwrap();
        assert_eq!(s.device_name, "xy");
        assert_eq!(s.bookmarks.len(), 1);
        assert_eq!(s.bookmarks[0].title, "title");
        assert_eq!(s.tabs.len(), 1);
        assert_eq!(s.tabs[0].space, "s1");
        assert_eq!(s.spaces.len(), 1);
        assert_eq!(s.spaces[0].icon, "");
        assert_eq!(s.folders[0].rule, Rule::Manual);
        assert_eq!(s.history, [visit("https://seen.example/", "Seen", 2, 7)]);
    }

    #[test]
    fn device_ids_cannot_name_other_files() {
        assert!(valid_device_id(ID_A));
        for bad in [
            "",
            "short",
            "../x../x../x",
            "a/b/c/d/e/f/g/h",
            "a b c d e f g h",
            "aaaaaaaa.tabs",
            &"a".repeat(41),
        ] {
            assert!(!valid_device_id(bad), "{bad}");
        }
    }

    #[test]
    fn only_names_of_sealed_files_are_taken() {
        assert_eq!(
            parse_name(&file_name(ID_A, Category::History)),
            Some((ID_A, Category::History))
        );
        for bad in [
            "aaaaaaaaaaaaaaaa.json",
            "aaaaaaaaaaaaaaaa.brjs",
            "aaaaaaaaaaaaaaaa.secrets.brjs",
            "aaaaaaaaaaaaaaaa.tabs.brjs.tmp",
            ".aaaaaaaaaaaaaaaa.tabs.tmp",
            "short.tabs.brjs",
            "keys.json",
            "..tabs.brjs",
        ] {
            assert_eq!(parse_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn bookmarks_from_other_devices_arrive_and_own_data_is_not_touched() {
        let mut d = Device::default();
        d.b.toggle_at("https://mine.com/", "Mine", 5);
        let mut r = snap(ID_B);
        r.bookmarks = vec![
            SyncBookmark {
                url: "https://theirs.com/".into(),
                title: "Theirs".into(),
                added: 20,
            },
            SyncBookmark {
                url: "https://mine.com".into(),
                title: "Mine?".into(),
                added: 6,
            },
        ];
        let report = d.merge(&[r.clone()], ALL);
        assert_eq!(report.bookmarks_added, 1);
        assert_eq!(d.b.items()[0].url, "https://theirs.com/", "newest first");
        assert_eq!(d.b.items().iter().filter(|i| i.title == "Mine").count(), 1);
        // The second time nothing changes.
        assert!(!d.merge(&[r], ALL).changed());
    }

    #[test]
    fn a_device_never_merges_its_own_file() {
        let mut d = Device::default();
        let mut mine = snap(ID_A);
        mine.bookmarks = vec![SyncBookmark {
            url: "https://a.com/".into(),
            title: "A".into(),
            added: 1,
        }];
        mine.history = vec![visit("https://a.com/", "A", 1, NOW)];
        assert!(!d.merge(&[mine], ALL).changed());
        assert!(d.b.items().is_empty() && d.h.is_empty());
    }

    #[test]
    fn removing_on_one_device_removes_on_the_other_unless_saved_again_later() {
        let mut d = Device::default();
        d.b.toggle_at("https://a.com/", "A", 10);
        d.b.toggle_at("https://b.com/", "B", 50);
        let mut r = snap(ID_B);
        r.removed = vec![
            Removal {
                url: "https://a.com/".into(),
                at: 30,
            },
            Removal {
                url: "https://b.com/".into(),
                at: 30,
            },
        ];
        let report = d.merge(&[r], ALL);
        assert_eq!(report.bookmarks_removed, 1);
        assert!(!d.b.contains("https://a.com/"));
        assert!(d.b.contains("https://b.com/"), "saved after the removal");
        // And what was removed here is not brought back by a device that still has it.
        let mut stale = snap(ID_B);
        stale.bookmarks = vec![SyncBookmark {
            url: "https://a.com/".into(),
            title: "A".into(),
            added: 10,
        }];
        assert!(!d.merge(&[stale], ALL).changed());
        assert!(!d.b.contains("https://a.com/"));
    }

    #[test]
    fn spaces_and_folders_are_matched_by_name_and_only_added() {
        let mut d = Device::default();
        let mut r = snap(ID_B);
        r.spaces = vec![
            SyncSpace {
                name: "principal".into(),
                icon: "user".into(),
            },
            SyncSpace {
                name: "Clase".into(),
                icon: "backpack".into(),
            },
        ];
        r.folders = vec![
            SyncFolder {
                space: "Clase".into(),
                name: "Mates".into(),
                rule: Rule::Manual,
            },
            SyncFolder {
                space: "Nada".into(),
                name: "Perdida".into(),
                rule: Rule::Manual,
            },
        ];
        let report = d.merge(&[r.clone()], ALL);
        assert_eq!((report.spaces_added, report.folders_added), (1, 1));
        let clase = d.s.all().iter().find(|x| x.name == "Clase").unwrap();
        assert_eq!(clase.icon, "backpack");
        assert_eq!(d.s.all().len(), 2, "Principal is the same as principal");
        assert_eq!(d.f.in_space(clase.id).count(), 1);
        assert!(!d.merge(&[r], ALL).changed());
    }

    #[test]
    fn only_what_is_shared_is_merged() {
        let mut d = Device::default();
        let mut r = snap(ID_B);
        r.bookmarks = vec![SyncBookmark {
            url: "https://a.com/".into(),
            title: "A".into(),
            added: 1,
        }];
        r.spaces = vec![SyncSpace {
            name: "Clase".into(),
            icon: String::new(),
        }];
        r.history = vec![visit("https://a.com/", "A", 1, NOW)];
        let only_spaces = Share {
            bookmarks: false,
            spaces: true,
            tabs: false,
            history: false,
            passwords: false,
        };
        let report = d.merge(&[r], only_spaces);
        assert_eq!((report.bookmarks_added, report.spaces_added), (0, 1));
        assert!(d.h.is_empty());
    }

    #[test]
    fn history_of_other_devices_arrives_once() {
        let mut d = Device::default();
        d.h.record("https://both.example/", "Both", NOW - 2 * DAY);
        let mut r = snap(ID_B);
        r.history = vec![
            visit("https://theirs.example/", "Theirs", 3, NOW - DAY),
            visit("https://both.example", "Both, later", 4, NOW - DAY / 2),
        ];
        let report = d.merge(&[r.clone()], ALL);
        assert_eq!((report.history.added, report.history.updated), (1, 1));
        assert_eq!(d.h.len(), 2);
        let both = &d.h.items()[0];
        assert_eq!((both.title.as_str(), both.visits), ("Both, later", 4));
        assert_eq!(both.last, NOW - DAY / 2);
        assert!(
            !d.merge(&[r], ALL).changed(),
            "the same again changes nothing"
        );
    }

    #[test]
    fn what_is_forgotten_on_one_device_is_forgotten_on_the_other() {
        let mut d = Device::default();
        d.h.record("https://a.example/", "A", NOW - 3 * DAY);
        d.h.record("https://b.example/", "B", NOW - 3 * DAY);
        d.h.record("https://c.example/", "C", NOW - 10 * DAY);
        // The other device forgot A two days ago and cleared the day C was seen.
        let mut other = Device::default();
        other.h.forget("https://a.example/", NOW - 2 * DAY);
        other.h.forget_since(NOW - 11 * DAY, NOW - 9 * DAY);
        let r = other.capture(ID_B, ALL, NOW);
        let report = d.merge(&[r], ALL);
        assert_eq!(report.history.removed, 2);
        let left: Vec<&str> = d.h.items().iter().map(|v| v.url.as_str()).collect();
        assert_eq!(left, ["https://b.example/"]);
        // A device that still lists them does not bring them back, but a visit after the
        // forgetting is a new one.
        let mut stale = snap("cccccccccccccccc");
        stale.history = vec![
            visit("https://a.example/", "A", 1, NOW - 3 * DAY),
            visit("https://c.example/", "C", 1, NOW - 10 * DAY),
        ];
        assert!(!d.merge(&[stale.clone()], ALL).changed());
        stale.history[0].last = NOW - DAY;
        assert_eq!(d.merge(&[stale], ALL).history.added, 1);
    }

    /// A password made at run time: a literal handed to `put` reads like a hard-coded one.
    fn secret(tag: &str) -> String {
        Sha256::digest(tag.as_bytes())
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn vault() -> Vault {
        Vault::create_with("correct horse", 64, 1, 1).unwrap()
    }

    fn login(origin: &str, user: &str, pw: &str, modified: u64) -> SyncLogin {
        SyncLogin {
            origin: origin.into(),
            username: user.into(),
            password: pw.into(),
            totp: String::new(),
            created: modified,
            modified,
        }
    }

    fn with_login(id: &str) -> Snapshot {
        let mut s = snap(id);
        s.logins = vec![login("https://bank.example", "ana", "s3cret-pw", 7)];
        s
    }

    #[test]
    fn passwords_are_shared_only_when_chosen_and_the_vault_is_open() {
        let mut d = Device::default();
        let mut v = vault();
        v.put("https://bank.example/login", "ana", &secret("bank"), 5);
        d.v = Some(v);
        let snap = d.capture(ID_A, ALL, NOW);
        assert_eq!(snap.logins.len(), 1);
        let part = snap.part(Category::Passwords);
        assert_eq!(part.logins.len(), 1);
        for other in [Category::Library, Category::Tabs, Category::History] {
            assert!(snap.part(other).logins.is_empty(), "{other:?}");
        }
        assert!(!snap
            .part(Category::Tabs)
            .to_json()
            .contains(&secret("bank")));
        assert!(part.to_json().contains(&secret("bank")));
        // Chosen off: nothing, even with the vault open.
        let no_passwords = Share {
            passwords: false,
            ..ALL
        };
        assert!(d.capture(ID_A, no_passwords, NOW).logins.is_empty());
        // Chosen on but the vault is locked: nothing is captured.
        d.v = None;
        assert!(d.capture(ID_A, ALL, NOW).logins.is_empty());
    }

    #[test]
    fn logins_of_other_devices_arrive_only_in_an_open_vault() {
        let remote = with_login(ID_B);
        // A locked vault takes nothing, and nothing is lost: it arrives once it opens.
        let mut d = Device::default();
        assert!(!d.merge(std::slice::from_ref(&remote), ALL).logins.changed());
        d.v = Some(vault());
        let report = d.merge(std::slice::from_ref(&remote), ALL);
        assert_eq!(report.logins.added, 1);
        assert!(report.changed());
        let kept = d.v.as_ref().unwrap().logins();
        assert_eq!(
            (kept[0].username.as_str(), kept[0].password.as_str()),
            ("ana", "s3cret-pw")
        );
        // Chosen off: an open vault is not touched either.
        let mut off = Device {
            v: Some(vault()),
            ..Device::default()
        };
        let no_passwords = Share {
            passwords: false,
            ..ALL
        };
        assert!(!off.merge(&[remote], no_passwords).logins.changed());
        assert!(off.v.as_ref().unwrap().logins().is_empty());
    }

    #[test]
    fn a_hostile_snapshot_cannot_bring_bad_logins() {
        let mut s = with_login(ID_B);
        s.logins.push(login("http://plain.example", "x", "y", 1));
        s.logins.push(login("https://empty.example", "x", "", 1));
        s.logins.push(login("not a url", "x", "y", 1));
        s.logins
            .push(login("https://long.example", "x", &"p".repeat(5000), 1));
        s.logins.push(login("https://Upper.example", "x", "y", 1));
        let read = Snapshot::from_json(&s.to_json()).unwrap();
        assert_eq!(read.logins.len(), 1);
        assert_eq!(read.logins[0].origin, "https://bank.example");
    }

    #[test]
    fn passwords_never_show_in_debug_output() {
        let s = with_login(ID_A);
        assert!(!format!("{s:?}").contains("s3cret-pw"));
        let put = Write::Put(Zeroizing::new(s.to_json()));
        assert!(!format!("{put:?}").contains("s3cret-pw"));
    }

    #[test]
    fn password_files_are_read_only_with_the_vault_open_and_not_kept_afterwards() {
        let cloud = scratch("passwords");
        let key = DataKey::generate().unwrap();
        let b = with_login(ID_B);
        let writes = all_of(&b);
        round(&cloud, ID_B, &key, &writes, &mut Peers::default()).unwrap();
        // Locked: the file is there but is neither read nor kept in memory.
        let mut peers = Peers::default();
        let locked = Own {
            id: ID_A,
            key: &key,
            key_file: "",
            writes: &[],
            plain: Plain::Delete,
            read_passwords: false,
        };
        exchange(&cloud, &locked, &mut peers).unwrap();
        assert!(peers.snapshots()[0].logins.is_empty());
        assert_eq!(peers.snapshots()[0].bookmarks.len(), 0);
        // Open: it is read.
        let open = Own {
            read_passwords: true,
            ..locked
        };
        assert!(exchange(&cloud, &open, &mut peers).unwrap().changed);
        assert_eq!(peers.snapshots()[0].logins.len(), 1);
        // Taken into the vault: wiped from memory, and not read again while the file is the same.
        peers.forget_logins();
        assert!(peers.snapshots().iter().all(|s| s.logins.is_empty()));
        assert!(!exchange(&cloud, &open, &mut peers).unwrap().changed);
        assert!(peers.snapshots().iter().all(|s| s.logins.is_empty()));
        // The vault locks and opens again: the file is read once more, so nothing is missed.
        exchange(&cloud, &locked, &mut peers).unwrap();
        assert!(exchange(&cloud, &open, &mut peers).unwrap().changed);
        assert_eq!(peers.snapshots()[0].logins.len(), 1);
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn a_plain_file_cannot_bring_logins() {
        let cloud = scratch("plainpw");
        let dir = cloud.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let key = DataKey::generate().unwrap();
        let old_a = "00000001000000020000000a";
        let old_b = "00000001000000020000000b";
        let mut old = with_login(old_b);
        old.bookmarks = vec![SyncBookmark {
            url: "https://b.example/".into(),
            title: "B".into(),
            added: 1,
        }];
        std::fs::write(dir.join(format!("{old_b}.json")), old.to_json()).unwrap();
        let own = Own {
            id: old_a,
            key: &key,
            key_file: "",
            writes: &[],
            plain: Plain::ReadAndDelete,
            read_passwords: true,
        };
        let first = exchange(&cloud, &own, &mut Peers::default()).unwrap();
        assert_eq!(first.plain.len(), 1);
        assert_eq!(first.plain[0].bookmarks.len(), 1);
        assert!(first.plain[0].logins.is_empty() && first.plain[0].login_removals.is_empty());
        let _ = std::fs::remove_dir_all(cloud);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brujula-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every part of `snap`, to be written.
    fn all_of(snap: &Snapshot) -> Vec<(Category, Write)> {
        Category::ALL
            .into_iter()
            .map(|c| (c, Write::Put(Zeroizing::new(snap.part(c).to_json()))))
            .collect()
    }

    fn round(
        cloud: &Path,
        id: &str,
        key: &DataKey,
        writes: &[(Category, Write)],
        peers: &mut Peers,
    ) -> Result<Round, ExchangeError> {
        let own = Own {
            id,
            key,
            key_file: "",
            writes,
            plain: Plain::Delete,
            read_passwords: true,
        };
        exchange(cloud, &own, peers)
    }

    fn with_bookmark(id: &str, url: &str) -> Snapshot {
        let mut s = snap(id);
        s.bookmarks.push(SyncBookmark {
            url: url.into(),
            title: "A".into(),
            added: 5,
        });
        s.tabs.push(SyncTab {
            url: "https://tab.example/".into(),
            title: "Tab".into(),
            space: "Principal".into(),
            folder: String::new(),
            pinned: false,
        });
        s.history.push(visit("https://seen.example/", "Seen", 1, 9));
        s
    }

    #[test]
    fn devices_exchange_through_a_folder_and_the_folder_cannot_read_it() {
        let cloud = scratch("exchange");
        let key = DataKey::generate().unwrap();
        let a = with_bookmark(ID_A, "https://secret.example/");
        // The first device finds nobody else; the second finds the first and not itself.
        let mut seen_by_a = Peers::default();
        let first = round(&cloud, ID_A, &key, &all_of(&a), &mut seen_by_a).unwrap();
        assert!(!first.changed && seen_by_a.snapshots().is_empty());
        let mut seen_by_b = Peers::default();
        let second = round(&cloud, ID_B, &key, &all_of(&snap(ID_B)), &mut seen_by_b).unwrap();
        assert!(second.changed);
        assert_eq!(seen_by_b.snapshots(), std::slice::from_ref(&a));
        // Nothing in the folder says an address, a title or a device name.
        for entry in std::fs::read_dir(cloud.join(FOLDER)).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            for word in ["example", "Tab", "Seen", "bookmarks", "https"] {
                assert!(!text.contains(word), "{:?} says {word}", entry.file_name());
            }
        }
        // A round with nothing new reads nothing again.
        let quiet = round(&cloud, ID_B, &key, &[], &mut seen_by_b).unwrap();
        assert!(!quiet.changed);
        assert_eq!(seen_by_b.snapshots().len(), 1);
        // A device that stops sharing a category takes its file away, and the others notice.
        let drop_history = [(Category::History, Write::Remove)];
        round(&cloud, ID_A, &key, &drop_history, &mut seen_by_a).unwrap();
        assert!(!cloud
            .join(FOLDER)
            .join(file_name(ID_A, Category::History))
            .exists());
        let after = round(&cloud, ID_B, &key, &[], &mut seen_by_b).unwrap();
        assert!(after.changed);
        assert!(seen_by_b.snapshots()[0].history.is_empty());
        assert_eq!(seen_by_b.snapshots()[0].bookmarks.len(), 1);
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn a_missing_cloud_folder_is_not_created() {
        let cloud = scratch("missing");
        let gone = cloud.join("Nube-desconectada");
        let key = DataKey::generate().unwrap();
        let writes = all_of(&snap(ID_A));
        assert!(round(&gone, ID_A, &key, &writes, &mut Peers::default()).is_err());
        assert!(read_key_file(&gone).is_err());
        assert!(write_key_file(&gone, "x", false).is_err());
        assert!(!gone.exists());
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn strange_files_in_the_cloud_folder_are_ignored() {
        let cloud = scratch("strange");
        let dir = cloud.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let key = DataKey::generate().unwrap();
        let seal = |id: &str, category: Category, snap: &Snapshot| {
            key.seal(id, category.name(), snap.to_json().as_bytes())
                .unwrap()
        };
        let tabs = Category::Tabs;
        let good = with_bookmark(ID_B, "https://b.example/").part(tabs);
        // A good file.
        std::fs::write(dir.join(file_name(ID_B, tabs)), seal(ID_B, tabs, &good)).unwrap();
        // The same bytes under another device's name, and under another category.
        let c = "cccccccccccccccc";
        std::fs::write(dir.join(file_name(c, tabs)), seal(ID_B, tabs, &good)).unwrap();
        std::fs::write(
            dir.join(file_name(ID_B, Category::Library)),
            seal(ID_B, tabs, &good),
        )
        .unwrap();
        // Sealed for a device, but saying it is another one.
        let d = "dddddddddddddddd";
        std::fs::write(dir.join(file_name(d, tabs)), seal(d, tabs, &good)).unwrap();
        // A changed byte, plain text, a file of another key, a huge one, a link.
        let mut flipped = seal("eeeeeeeeeeeeeeee", tabs, &snap("eeeeeeeeeeeeeeee"));
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        std::fs::write(dir.join(file_name("eeeeeeeeeeeeeeee", tabs)), flipped).unwrap();
        std::fs::write(
            dir.join(file_name("ffffffffffffffff", tabs)),
            snap("ffffffffffffffff").to_json(),
        )
        .unwrap();
        let other = DataKey::generate().unwrap();
        let g = "gggggggggggggggg";
        std::fs::write(
            dir.join(file_name(g, tabs)),
            other
                .seal(g, tabs.name(), snap(g).to_json().as_bytes())
                .unwrap(),
        )
        .unwrap();
        let big = vec![b'x'; usize::try_from(MAX_FILE_BYTES).unwrap() + 1];
        std::fs::write(dir.join(file_name("hhhhhhhhhhhhhhhh", tabs)), big).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            dir.join(file_name(ID_B, tabs)),
            dir.join(file_name("iiiiiiiiiiiiiiii", tabs)),
        )
        .unwrap();
        // Names that are not ours.
        std::fs::write(dir.join("notes.tabs.brjs"), seal(ID_B, tabs, &good)).unwrap();
        std::fs::write(dir.join("..tabs.brjs"), seal(ID_B, tabs, &good)).unwrap();

        let mut peers = Peers::default();
        round(&cloud, ID_A, &key, &[], &mut peers).unwrap();
        let seen = peers.snapshots();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].device_id, ID_B);
        assert_eq!(seen[0].tabs.len(), 1);
        assert!(seen[0].bookmarks.is_empty(), "a tabs file only says tabs");
        assert_eq!(peers.other_key(), 1);
        assert_eq!(peers.damaged(), 5);
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn a_tabs_file_cannot_smuggle_other_data() {
        let cloud = scratch("smuggle");
        let dir = cloud.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let key = DataKey::generate().unwrap();
        // A whole snapshot sealed as the tabs file: only its tabs count.
        let whole = with_bookmark(ID_B, "https://b.example/");
        let sealed = key
            .seal(ID_B, Category::Tabs.name(), whole.to_json().as_bytes())
            .unwrap();
        std::fs::write(dir.join(file_name(ID_B, Category::Tabs)), sealed).unwrap();
        let mut peers = Peers::default();
        round(&cloud, ID_A, &key, &[], &mut peers).unwrap();
        let seen = peers.snapshots();
        assert_eq!(seen[0].tabs.len(), 1);
        assert!(seen[0].bookmarks.is_empty() && seen[0].history.is_empty());
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn a_folder_that_is_really_a_file_stops_the_round() {
        let cloud = scratch("notdir");
        std::fs::write(cloud.join(FOLDER), "x").unwrap();
        let key = DataKey::generate().unwrap();
        let writes = all_of(&snap(ID_A));
        assert!(round(&cloud, ID_A, &key, &writes, &mut Peers::default()).is_err());
        assert!(read_key_file(&cloud).is_err());
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn plain_files_of_older_versions_are_read_once_and_deleted() {
        let cloud = scratch("plain");
        let dir = cloud.join(FOLDER);
        std::fs::create_dir_all(&dir).unwrap();
        let key = DataKey::generate().unwrap();
        // The ids of those versions: 24 hexadecimal digits.
        let (old_a, old_b) = ("0123456789abcdef01234567", "89abcdef0123456789abcdef");
        let mut old = with_bookmark(old_b, "https://old.example/");
        old.version = 1;
        std::fs::write(dir.join(format!("{old_b}.json")), old.to_json()).unwrap();
        std::fs::write(dir.join(format!("{old_a}.json")), snap(old_a).to_json()).unwrap();
        std::fs::write(dir.join("notes.json"), "mine").unwrap();
        // A name that is a valid id now but not one that old versions made.
        std::fs::write(dir.join("documents.json"), "mine").unwrap();
        let own = Own {
            id: old_a,
            key: &key,
            key_file: "",
            writes: &[],
            plain: Plain::ReadAndDelete,
            read_passwords: true,
        };
        let mut peers = Peers::default();
        let first = exchange(&cloud, &own, &mut peers).unwrap();
        assert_eq!(first.plain_deleted, 2);
        assert_eq!(first.plain.len(), 1, "the other device's, not its own");
        assert_eq!(first.plain[0].bookmarks.len(), 1);
        assert!(
            first.plain[0].history.is_empty(),
            "a plain file is not believed about the history"
        );
        assert!(peers.snapshots().is_empty(), "a plain file is not a peer");
        assert!(!dir.join(format!("{old_b}.json")).exists());
        assert!(!dir.join(format!("{old_a}.json")).exists());
        assert!(dir.join("notes.json").exists(), "not one of ours");
        assert!(dir.join("documents.json").exists(), "not one of ours");
        // One that an old version writes later is deleted unread.
        std::fs::write(dir.join(format!("{old_b}.json")), old.to_json()).unwrap();
        let later = round(&cloud, old_a, &key, &[], &mut peers).unwrap();
        assert_eq!((later.plain_deleted, later.plain.len()), (1, 0));
        let _ = std::fs::remove_dir_all(cloud);
    }

    /// A key file with a cost small enough for a test would need the private maker, so these
    /// tests pay the real cost once.
    #[test]
    fn the_key_file_is_made_once_kept_and_noticed_when_replaced() {
        let cloud = scratch("keys");
        let key = DataKey::generate().unwrap();
        let text = KeyFile::wrap(&key, "una frase bien larga").unwrap();
        assert_eq!(read_key_file(&cloud).unwrap(), None);
        write_key_file(&cloud, &text, false).unwrap();
        assert_eq!(read_key_file(&cloud).unwrap().as_deref(), Some(&*text));
        // A second device that tries to make one finds it is already there.
        assert!(write_key_file(&cloud, "other", false).is_err());
        assert_eq!(read_key_file(&cloud).unwrap().as_deref(), Some(&*text));

        let a = with_bookmark(ID_A, "https://a.example/");
        let writes = all_of(&a);
        let own = Own {
            id: ID_A,
            key: &key,
            key_file: &text,
            writes: &writes,
            plain: Plain::Delete,
            read_passwords: true,
        };
        let mut peers = Peers::default();
        assert_eq!(exchange(&cloud, &own, &mut peers).unwrap().key_file, None);
        // The folder loses the key file: the device puts it back.
        let path = cloud.join(FOLDER).join(KEY_FILE);
        std::fs::remove_file(&path).unwrap();
        exchange(&cloud, &own, &mut peers).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // The same key under another phrase: the device takes the new text.
        let rewrapped = KeyFile::wrap(&key, "otra frase bien larga").unwrap();
        std::fs::write(&path, &rewrapped).unwrap();
        let round = exchange(&cloud, &own, &mut peers).unwrap();
        assert_eq!(round.key_file.as_deref(), Some(&*rewrapped));
        // Something that is not a key file stops the round and is left alone.
        std::fs::write(&path, "garbage").unwrap();
        assert!(matches!(
            exchange(&cloud, &own, &mut peers),
            Err(ExchangeError::Failed(_))
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "garbage");
        // Another key takes its place: this device stops, writes nothing, and the files sealed
        // under the old key are gone.
        let new_key = DataKey::generate().unwrap();
        let new_text = KeyFile::wrap(&new_key, "una frase nueva y larga").unwrap();
        write_key_file(&cloud, &new_text, true).unwrap();
        assert!(!cloud
            .join(FOLDER)
            .join(file_name(ID_A, Category::Tabs))
            .exists());
        assert_eq!(
            exchange(&cloud, &own, &mut peers).unwrap_err(),
            ExchangeError::KeyReplaced
        );
        assert!(!cloud
            .join(FOLDER)
            .join(file_name(ID_A, Category::Tabs))
            .exists());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new_text);
        let _ = std::fs::remove_dir_all(cloud);
    }
}

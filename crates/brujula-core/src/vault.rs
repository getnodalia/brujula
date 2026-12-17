//! The password vault: logins kept in one file, encrypted with a key made from a master
//! password. Nothing in the file is readable without it, not even which sites are saved.
//!
//! - The key comes from Argon2id (64 MiB, 3 passes) over the master password and a random salt.
//! - The text is sealed with XChaCha20-Poly1305 under a fresh random nonce each time it is
//!   written, so a file never repeats a nonce and a changed byte fails the open.
//! - Key, master password and every password are wiped from memory when they are dropped.
//! - The key can also be kept by the system keyring (see [`Vault::export_key`]): the browser then
//!   opens the file at login without asking for the master password. The file stays sealed on
//!   disk either way; the master password remains the way in when the keyring has no key.
//! - A login is saved and filled only for one origin: `https://host` (or `http://` for a local
//!   address), never for a sibling subdomain or another scheme.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Generate, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

const FORMAT: u32 = 1;
/// Argon2id cost: memory in KiB, passes, lanes.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;
/// Ceilings for the cost read from a file, so a crafted file cannot make opening it take
/// minutes or gigabytes.
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_PASSES: u32 = 10;
const MAX_LOGINS: usize = 10_000;
/// How long a removed login is remembered, so the devices that sync it remove it too. A device
/// that stays off longer than this brings the login back.
const REMOVAL_LIFETIME_MS: u64 = 90 * 24 * 3600 * 1000;
const MAX_REMOVALS: usize = 2000;
const MAX_FIELD: usize = 1024;
pub const MIN_MASTER: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    /// Wrong master password, or the file was changed.
    Unlock,
    /// Not a vault file, or one from a newer version.
    Format,
    /// The master password is too short.
    Weak,
    /// The system could not provide random bytes.
    Random,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unlock => "contraseña maestra incorrecta",
            Self::Format => "el archivo de contraseñas no es válido",
            Self::Weak => "la contraseña maestra debe tener al menos 8 caracteres",
            Self::Random => "el sistema no pudo generar datos aleatorios",
        })
    }
}

/// What a saved login holds. The password is wiped when the login is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct Login {
    #[zeroize(skip)]
    pub id: u64,
    #[zeroize(skip)]
    pub origin: String,
    pub username: String,
    pub password: String,
    /// The secret of the one-time codes (2FA) of this login: an `otpauth://` address or a base32
    /// key, empty when there is none.
    #[serde(default)]
    pub totp: String,
    #[zeroize(skip)]
    pub created: u64,
    #[zeroize(skip)]
    pub modified: u64,
}

/// A login as it travels between the devices of one user (see `sync`): what identifies it is the
/// origin and the user name, not the id, which means nothing on another device.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct SyncLogin {
    #[zeroize(skip)]
    pub origin: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub totp: String,
    #[zeroize(skip)]
    pub created: u64,
    #[zeroize(skip)]
    pub modified: u64,
}

impl std::fmt::Debug for SyncLogin {
    /// Never the password.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncLogin")
            .field("origin", &self.origin)
            .field("modified", &self.modified)
            .finish_non_exhaustive()
    }
}

/// A login that was removed, remembered for a while so that removing it on one device removes it
/// on the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRemoval {
    pub origin: String,
    pub username: String,
    pub at: u64,
}

/// What [`Vault::merge_synced`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LoginMerge {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

impl LoginMerge {
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }
}

/// What is sealed in the file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Contents {
    logins: Vec<Login>,
    /// Logins removed lately, for the devices that sync them.
    removed: Vec<LoginRemoval>,
    /// Sites the user asked never to be offered a save for.
    never: Vec<String>,
    next_id: u64,
}

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    nonce: String,
    data: String,
}

/// A vault file read and checked, not yet decrypted.
struct Parsed {
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: [u8; 16],
    nonce: Vec<u8>,
    data: Vec<u8>,
}

/// An unlocked vault: the logins, and the key to write them back.
pub struct Vault {
    contents: Contents,
    key: Zeroizing<[u8; 32]>,
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: [u8; 16],
}

fn derive(
    master: &str,
    salt: &[u8],
    memory: u32,
    passes: u32,
    lanes: u32,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    if memory > MAX_MEMORY_KIB || passes > MAX_PASSES || lanes == 0 || lanes > 8 {
        return Err(VaultError::Format);
    }
    let params = Params::new(memory, passes, lanes, Some(32)).map_err(|_| VaultError::Format)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(master.as_bytes(), salt, &mut *key)
        .map_err(|_| VaultError::Format)?;
    Ok(key)
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_FIELD)
        .collect()
}

/// `https://example.com` of a page address, or `None` when logins are not kept for it (not a web
/// page, or `http://` for anything but a local address, where a password would cross in clear).
pub fn origin_of(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]";
    match parsed.scheme() {
        "https" => {}
        "http" if local => {}
        _ => return None,
    }
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{host}{port}", parsed.scheme()))
}

impl Vault {
    /// A new, empty vault under `master`.
    pub fn create(master: &str) -> Result<Self, VaultError> {
        Self::create_with(master, MEMORY_KIB, PASSES, LANES)
    }

    pub(crate) fn create_with(
        master: &str,
        memory: u32,
        passes: u32,
        lanes: u32,
    ) -> Result<Self, VaultError> {
        if master.chars().count() < MIN_MASTER {
            return Err(VaultError::Weak);
        }
        let salt = <[u8; 16]>::try_generate().map_err(|_| VaultError::Random)?;
        let key = derive(master, &salt, memory, passes, lanes)?;
        Ok(Self {
            contents: Contents::default(),
            key,
            memory,
            passes,
            lanes,
            salt,
        })
    }

    /// Opens a vault file with its master password.
    pub fn open(text: &str, master: &str) -> Result<Self, VaultError> {
        let file = Self::parse(text)?;
        let key = derive(master, &file.salt, file.memory, file.passes, file.lanes)?;
        Self::unseal(file, key)
    }

    /// Opens a vault file with the key [`Vault::export_key`] gave, without the master password.
    /// A key that is not this file's (the password was changed, the file was replaced) is
    /// `Unlock`, as a wrong master password is.
    pub fn open_with_key(text: &str, key: &str) -> Result<Self, VaultError> {
        let file = Self::parse(text)?;
        let bytes = B64
            .decode(key.trim())
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
            .ok_or(VaultError::Unlock)?;
        Self::unseal(file, Zeroizing::new(bytes))
    }

    /// The key that seals this vault, as text for the system keyring. It opens this file as it is
    /// now; it stops working when the master password is changed (a new key is made then).
    pub fn export_key(&self) -> Zeroizing<String> {
        Zeroizing::new(B64.encode(*self.key))
    }

    fn parse(text: &str) -> Result<Parsed, VaultError> {
        let file: File = serde_json::from_str(text).map_err(|_| VaultError::Format)?;
        if file.v != FORMAT {
            return Err(VaultError::Format);
        }
        let salt: [u8; 16] = B64
            .decode(&file.salt)
            .ok()
            .and_then(|s| s.try_into().ok())
            .ok_or(VaultError::Format)?;
        let nonce = B64.decode(&file.nonce).map_err(|_| VaultError::Format)?;
        if nonce.len() != 24 {
            return Err(VaultError::Format);
        }
        let data = B64.decode(&file.data).map_err(|_| VaultError::Format)?;
        Ok(Parsed {
            memory: file.memory,
            passes: file.passes,
            lanes: file.lanes,
            salt,
            nonce,
            data,
        })
    }

    fn unseal(file: Parsed, key: Zeroizing<[u8; 32]>) -> Result<Self, VaultError> {
        let cipher = XChaCha20Poly1305::new((&*key).into());
        let nonce = XNonce::try_from(file.nonce.as_slice()).map_err(|_| VaultError::Format)?;
        let plain = Zeroizing::new(
            cipher
                .decrypt(&nonce, file.data.as_ref())
                .map_err(|_| VaultError::Unlock)?,
        );
        let mut contents: Contents =
            serde_json::from_slice(&plain).map_err(|_| VaultError::Format)?;
        contents.logins.truncate(MAX_LOGINS);
        contents
            .logins
            .retain(|l| origin_of(&l.origin).as_deref() == Some(l.origin.as_str()));
        Ok(Self {
            contents,
            key,
            memory: file.memory,
            passes: file.passes,
            lanes: file.lanes,
            salt: file.salt,
        })
    }

    /// The text to write to the file: the vault sealed under a fresh nonce.
    pub fn seal(&self) -> Result<String, VaultError> {
        let cipher = XChaCha20Poly1305::new((&*self.key).into());
        let nonce = chacha20poly1305::XNonce::try_generate().map_err(|_| VaultError::Random)?;
        let plain =
            Zeroizing::new(serde_json::to_vec(&self.contents).map_err(|_| VaultError::Format)?);
        let data = cipher
            .encrypt(&nonce, plain.as_ref())
            .map_err(|_| VaultError::Format)?;
        serde_json::to_string(&File {
            v: FORMAT,
            memory: self.memory,
            passes: self.passes,
            lanes: self.lanes,
            salt: B64.encode(self.salt),
            nonce: B64.encode(nonce),
            data: B64.encode(data),
        })
        .map_err(|_| VaultError::Format)
    }

    /// Changes the master password: a new salt and key, the same logins.
    pub fn change_master(&mut self, master: &str) -> Result<(), VaultError> {
        if master.chars().count() < MIN_MASTER {
            return Err(VaultError::Weak);
        }
        let salt = <[u8; 16]>::try_generate().map_err(|_| VaultError::Random)?;
        self.key = derive(master, &salt, self.memory, self.passes, self.lanes)?;
        self.salt = salt;
        Ok(())
    }

    /// Prepares a new master password while keeping the current vault usable until it is saved.
    pub fn with_new_master(&self, master: &str) -> Result<Self, VaultError> {
        let mut updated = Self {
            contents: self.contents.clone(),
            key: self.key.clone(),
            memory: self.memory,
            passes: self.passes,
            lanes: self.lanes,
            salt: self.salt,
        };
        updated.change_master(master)?;
        Ok(updated)
    }

    /// Checks `master` against this vault without touching it.
    pub fn is_master(&self, master: &str) -> bool {
        derive(master, &self.salt, self.memory, self.passes, self.lanes)
            .is_ok_and(|k| *k == *self.key)
    }

    pub fn logins(&self) -> &[Login] {
        &self.contents.logins
    }

    pub fn never(&self) -> &[String] {
        &self.contents.never
    }

    /// The logins saved for the origin of `url`, the latest used first.
    pub fn for_page(&self, url: &str) -> Vec<&Login> {
        let Some(origin) = origin_of(url) else {
            return Vec::new();
        };
        let mut found: Vec<&Login> = self
            .contents
            .logins
            .iter()
            .filter(|l| l.origin == origin)
            .collect();
        found.sort_by_key(|l| std::cmp::Reverse(l.modified));
        found
    }

    /// What saving `username`/`password` for `url` would do.
    pub fn check(&self, url: &str, username: &str, password: &str) -> Offer {
        let Some(origin) = origin_of(url) else {
            return Offer::Nothing;
        };
        if password.is_empty() || self.contents.never.contains(&origin) {
            return Offer::Nothing;
        }
        match self
            .contents
            .logins
            .iter()
            .find(|l| l.origin == origin && l.username == username)
        {
            Some(l) if l.password == password => Offer::Nothing,
            Some(l) => Offer::Update(l.id),
            None => Offer::Save,
        }
    }

    /// Saves a login, or replaces the password of the one with the same user on that origin.
    /// Returns the id, or `None` for what is not kept.
    pub fn put(&mut self, url: &str, username: &str, password: &str, now: u64) -> Option<u64> {
        let origin = origin_of(url)?;
        if password.is_empty() || password.len() > MAX_FIELD {
            return None;
        }
        let username = clean(username);
        self.contents
            .removed
            .retain(|r| !(r.origin == origin && r.username == username));
        if let Some(l) = self
            .contents
            .logins
            .iter_mut()
            .find(|l| l.origin == origin && l.username == username)
        {
            l.password = password.to_owned();
            l.modified = now;
            return Some(l.id);
        }
        if self.contents.logins.len() >= MAX_LOGINS {
            return None;
        }
        self.contents.next_id += 1;
        let id = self.contents.next_id;
        self.contents.logins.insert(
            0,
            Login {
                id,
                origin,
                username,
                password: password.to_owned(),
                totp: String::new(),
                created: now,
                modified: now,
            },
        );
        Some(id)
    }

    /// Removes login `id` and remembers it (see [`LoginRemoval`]).
    pub fn remove(&mut self, id: u64, now: u64) {
        let Some(at) = self.contents.logins.iter().position(|l| l.id == id) else {
            return;
        };
        let gone = self.contents.logins.remove(at);
        self.note_removal(&gone.origin, &gone.username, now);
    }

    fn note_removal(&mut self, origin: &str, username: &str, at: u64) {
        match self
            .contents
            .removed
            .iter_mut()
            .find(|r| r.origin == origin && r.username == username)
        {
            Some(r) => r.at = r.at.max(at),
            None => self.contents.removed.push(LoginRemoval {
                origin: origin.to_owned(),
                username: username.to_owned(),
                at,
            }),
        }
        self.prune_removals(at);
    }

    fn prune_removals(&mut self, now: u64) {
        self.contents
            .removed
            .retain(|r| now.saturating_sub(r.at) < REMOVAL_LIFETIME_MS);
        self.contents
            .removed
            .sort_by_key(|r| std::cmp::Reverse(r.at));
        self.contents.removed.truncate(MAX_REMOVALS);
    }

    /// The logins as they are shared with the other devices of the user.
    pub fn sync_logins(&self) -> Vec<SyncLogin> {
        self.contents
            .logins
            .iter()
            .map(|l| SyncLogin {
                origin: l.origin.clone(),
                username: l.username.clone(),
                password: l.password.clone(),
                totp: l.totp.clone(),
                created: l.created,
                modified: l.modified,
            })
            .collect()
    }

    /// The removals still remembered.
    pub fn sync_removals(&self) -> &[LoginRemoval] {
        &self.contents.removed
    }

    /// Brings in what another device says. A login is the same one when origin and user name are:
    /// the one changed last wins (on a tie the greater password, so every device ends with the
    /// same), and a removal wins over what was last changed before it. Times from the future are
    /// brought back to `now`, so a wrong clock cannot make a login unchangeable. What is not a
    /// valid login here (another scheme than https, an empty password, a bad 2FA secret) is not
    /// taken, as if it had been typed.
    pub fn merge_synced(
        &mut self,
        logins: &[SyncLogin],
        removals: &[LoginRemoval],
        now: u64,
    ) -> LoginMerge {
        let mut merged = LoginMerge::default();
        for r in removals.iter().take(MAX_LOGINS) {
            let at = r.at.min(now);
            let username = clean(&r.username);
            if origin_of(&r.origin).as_deref() != Some(r.origin.as_str())
                || now.saturating_sub(at) >= REMOVAL_LIFETIME_MS
            {
                continue;
            }
            let found = self
                .contents
                .logins
                .iter()
                .position(|l| l.origin == r.origin && l.username == username);
            match found {
                // Changed here after it was removed there: it stays.
                Some(i) if self.contents.logins[i].modified > at => {}
                Some(i) => {
                    self.contents.logins.remove(i);
                    merged.removed += 1;
                    self.note_removal(&r.origin, &username, at);
                }
                None => self.note_removal(&r.origin, &username, at),
            }
        }
        for l in logins.iter().take(MAX_LOGINS) {
            let username = clean(&l.username);
            let valid = origin_of(&l.origin).as_deref() == Some(l.origin.as_str())
                && !l.password.is_empty()
                && l.password.len() <= MAX_FIELD
                && (l.totp.is_empty()
                    || (l.totp.len() <= MAX_FIELD && crate::totp::Totp::parse(&l.totp).is_some()));
            if !valid {
                continue;
            }
            let modified = l.modified.min(now);
            // Removed here after it was changed there: it stays removed.
            if self
                .contents
                .removed
                .iter()
                .any(|r| r.origin == l.origin && r.username == username && r.at >= modified)
            {
                continue;
            }
            let found = self
                .contents
                .logins
                .iter()
                .position(|m| m.origin == l.origin && m.username == username);
            match found {
                Some(i) => {
                    let mine = &mut self.contents.logins[i];
                    if (modified, &l.password, &l.totp)
                        > (mine.modified, &mine.password, &mine.totp)
                    {
                        mine.password.clone_from(&l.password);
                        mine.totp.clone_from(&l.totp);
                        mine.modified = modified;
                        merged.updated += 1;
                    }
                }
                None if self.contents.logins.len() < MAX_LOGINS => {
                    self.contents.next_id += 1;
                    let id = self.contents.next_id;
                    self.contents.logins.insert(
                        0,
                        Login {
                            id,
                            origin: l.origin.clone(),
                            username,
                            password: l.password.clone(),
                            totp: l.totp.clone(),
                            created: l.created.min(modified),
                            modified,
                        },
                    );
                    merged.added += 1;
                }
                None => {}
            }
        }
        if merged.changed() {
            self.prune_removals(now);
        }
        merged
    }

    /// Keeps the secret of the one-time codes of login `id` (what a site showed next to its QR
    /// code, or the `otpauth://` address in it), or takes it away when `secret` is `None`.
    /// Refuses, and keeps what there was, a text that is not a valid secret.
    pub fn set_totp(&mut self, id: u64, secret: Option<&str>, now: u64) -> bool {
        let value = match secret {
            Some(text) => {
                if crate::totp::Totp::parse(text).is_none() {
                    return false;
                }
                text.trim().to_owned()
            }
            None => String::new(),
        };
        let Some(l) = self.contents.logins.iter_mut().find(|l| l.id == id) else {
            return false;
        };
        l.totp = value;
        l.modified = now;
        true
    }

    pub fn find(&self, id: u64) -> Option<&Login> {
        self.contents.logins.iter().find(|l| l.id == id)
    }

    /// Never offer to save for the origin of `url`.
    pub fn never_for(&mut self, url: &str) {
        if let Some(origin) = origin_of(url) {
            if !self.contents.never.contains(&origin) {
                self.contents.never.push(origin);
            }
        }
    }

    pub fn forget_never(&mut self, origin: &str) {
        self.contents.never.retain(|o| o != origin);
    }
}

/// What the browser should offer after a page sent a login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    Nothing,
    Save,
    Update(u64),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Argon2 at full cost takes a second; tests use a small one.
    fn vault() -> Vault {
        Vault::create_with("correct horse", 64, 1, 1).unwrap()
    }

    #[test]
    fn a_vault_opens_only_with_its_master_password() {
        let mut v = vault();
        v.put("https://example.com/login", "anita.lopez", "s3cret", 1);
        let text = v.seal().unwrap();
        // Needles long enough that base64 of random bytes cannot contain them by chance.
        assert!(
            !text.contains("example.com")
                && !text.contains("s3cret")
                && !text.contains("anita.lopez")
        );
        let again = Vault::open(&text, "correct horse").unwrap();
        assert_eq!(again.logins().len(), 1);
        assert_eq!(again.logins()[0].password, "s3cret");
        assert_eq!(
            Vault::open(&text, "wrong horse").err(),
            Some(VaultError::Unlock)
        );
    }

    #[test]
    fn the_key_opens_the_file_without_the_master_password() {
        let mut v = vault();
        v.put("https://example.com/", "ana", &some_password(1), 1);
        let key = v.export_key();
        let text = v.seal().unwrap();
        let again = Vault::open_with_key(&text, &key).unwrap();
        assert_eq!(again.logins().len(), 1);
        // Garbage, a short key or another vault's key do not open it.
        assert_eq!(
            Vault::open_with_key(&text, "no es una clave").err(),
            Some(VaultError::Unlock)
        );
        assert_eq!(
            Vault::open_with_key(&text, "AAAA").err(),
            Some(VaultError::Unlock)
        );
        let other = Vault::create_with("another long one", 64, 1, 1).unwrap();
        assert_eq!(
            Vault::open_with_key(&text, &other.export_key()).err(),
            Some(VaultError::Unlock)
        );
        assert_eq!(
            Vault::open_with_key("not json", &key).err(),
            Some(VaultError::Format)
        );
    }

    #[test]
    fn changing_the_master_makes_the_old_key_stale() {
        let mut v = vault();
        v.put("https://a.example/", "ana", &some_password(2), 1);
        let old = v.export_key();
        v.change_master("another long one").unwrap();
        let text = v.seal().unwrap();
        assert_eq!(
            Vault::open_with_key(&text, &old).err(),
            Some(VaultError::Unlock)
        );
        assert!(Vault::open_with_key(&text, &v.export_key()).is_ok());
    }

    /// A password that is not written out in the source: these tests do not depend on its value.
    fn some_password(tag: u8) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        (u64::from(nanos) + u64::from(tag)).to_string()
    }

    #[test]
    fn the_secret_of_the_codes_is_kept_sealed_and_checked() {
        let mut v = vault();
        let id = v
            .put("https://example.com/", "ana", &some_password(1), 1)
            .unwrap();
        assert!(!v.set_totp(id, Some("not a key!"), 2));
        assert!(!v.set_totp(id + 1, Some("GEZDGNBVGY3TQOJQ"), 2));
        assert!(v.find(id).unwrap().totp.is_empty());
        assert!(v.set_totp(id, Some("  GEZDGNBVGY3TQOJQ \n"), 3));
        let text = v.seal().unwrap();
        assert!(!text.contains("GEZDGNBV"));
        let again = Vault::open(&text, "correct horse").unwrap();
        assert_eq!(again.find(id).unwrap().totp, "GEZDGNBVGY3TQOJQ");
        // A new password for the same user keeps the codes.
        let mut again = again;
        again.put("https://example.com/", "ana", &some_password(2), 4);
        assert_eq!(again.find(id).unwrap().totp, "GEZDGNBVGY3TQOJQ");
        assert!(again.set_totp(id, None, 5));
        assert!(again.find(id).unwrap().totp.is_empty());
    }

    #[test]
    fn a_vault_from_before_the_codes_still_opens() {
        // Old files hold logins without the field; the serde default covers them.
        let old: Contents = serde_json::from_str(
            r#"{"logins":[{"id":1,"origin":"https://a.example","username":"u","password":"p","created":1,"modified":1}],"never":[],"next_id":1}"#,
        )
        .unwrap();
        assert!(old.logins[0].totp.is_empty());
    }

    #[test]
    fn a_changed_file_does_not_open() {
        let mut v = vault();
        v.put("https://example.com/", "ana", "pw", 1);
        let text = v.seal().unwrap();
        let mut file: File = serde_json::from_str(&text).unwrap();
        let mut data = B64.decode(&file.data).unwrap();
        data[3] ^= 1;
        file.data = B64.encode(data);
        let broken = serde_json::to_string(&file).unwrap();
        assert_eq!(
            Vault::open(&broken, "correct horse").err(),
            Some(VaultError::Unlock)
        );
        assert_eq!(Vault::open("not json", "x").err(), Some(VaultError::Format));
        assert_eq!(
            Vault::open(&text.replace("\"v\":1", "\"v\":2"), "correct horse").err(),
            Some(VaultError::Format)
        );
    }

    #[test]
    fn every_seal_uses_a_new_nonce() {
        let v = vault();
        let (a, b): (File, File) = (
            serde_json::from_str(&v.seal().unwrap()).unwrap(),
            serde_json::from_str(&v.seal().unwrap()).unwrap(),
        );
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.data, b.data);
    }

    #[test]
    fn a_crafted_cost_is_refused_before_any_work() {
        let v = vault();
        let mut file: File = serde_json::from_str(&v.seal().unwrap()).unwrap();
        file.memory = u32::MAX;
        let text = serde_json::to_string(&file).unwrap();
        assert_eq!(
            Vault::open(&text, "correct horse").err(),
            Some(VaultError::Format)
        );
    }

    #[test]
    fn short_master_passwords_are_refused() {
        assert_eq!(
            Vault::create_with("short", 64, 1, 1).err(),
            Some(VaultError::Weak)
        );
        let mut v = vault();
        assert_eq!(v.change_master("1234567").err(), Some(VaultError::Weak));
    }

    #[test]
    fn changing_the_master_keeps_the_logins() {
        let mut v = vault();
        v.put("https://a.example/", "ana", "pw", 1);
        v.change_master("another long one").unwrap();
        let text = v.seal().unwrap();
        assert!(Vault::open(&text, "correct horse").is_err());
        assert_eq!(
            Vault::open(&text, "another long one")
                .unwrap()
                .logins()
                .len(),
            1
        );
        assert!(v.is_master("another long one") && !v.is_master("correct horse"));
    }

    #[test]
    fn logins_belong_to_one_origin() {
        let mut v = vault();
        v.put("https://example.com/a", "ana", "pw1", 1);
        assert_eq!(v.for_page("https://example.com/other?x=1").len(), 1);
        assert!(v.for_page("https://sub.example.com/").is_empty());
        assert!(v.for_page("http://example.com/").is_empty());
        assert!(v.for_page("https://example.com:8443/").is_empty());
        assert!(v.for_page("https://example.com.evil.test/").is_empty());
    }

    #[test]
    fn only_secure_or_local_pages_keep_logins() {
        assert_eq!(
            origin_of("https://Example.com/x"),
            Some("https://example.com".into())
        );
        assert_eq!(
            origin_of("http://localhost:3000/"),
            Some("http://localhost:3000".into())
        );
        assert_eq!(origin_of("http://example.com/"), None);
        assert_eq!(origin_of("file:///etc/passwd"), None);
        assert_eq!(origin_of("javascript:alert(1)"), None);
        let mut v = vault();
        assert_eq!(v.put("http://example.com/", "a", "b", 1), None);
    }

    #[test]
    fn saving_the_same_user_updates_the_password() {
        let mut v = vault();
        assert_eq!(v.check("https://e.example/", "ana", "one"), Offer::Save);
        let id = v.put("https://e.example/", "ana", "one", 1).unwrap();
        assert_eq!(v.check("https://e.example/", "ana", "one"), Offer::Nothing);
        assert_eq!(
            v.check("https://e.example/", "ana", "two"),
            Offer::Update(id)
        );
        assert_eq!(v.put("https://e.example/", "ana", "two", 2), Some(id));
        assert_eq!(v.logins().len(), 1);
        assert_eq!(v.find(id).unwrap().password, "two");
        assert_eq!(v.check("https://e.example/", "ben", "x"), Offer::Save);
        assert_eq!(v.check("https://e.example/", "ana", ""), Offer::Nothing);
    }

    #[test]
    fn a_site_can_be_marked_never() {
        let mut v = vault();
        v.never_for("https://bank.example/login");
        assert_eq!(v.check("https://bank.example/", "a", "b"), Offer::Nothing);
        v.forget_never("https://bank.example");
        assert_eq!(v.check("https://bank.example/", "a", "b"), Offer::Save);
    }

    #[test]
    fn the_latest_login_comes_first_and_removal_works() {
        let mut v = vault();
        let a = v.put("https://e.example/", "ana", "1", 1).unwrap();
        let b = v.put("https://e.example/", "ben", "2", 5).unwrap();
        assert_eq!(v.for_page("https://e.example/")[0].id, b);
        v.remove(b, 9);
        assert_eq!(v.for_page("https://e.example/")[0].id, a);
        assert!(v.find(b).is_none());
    }

    #[test]
    fn control_characters_are_cleaned_from_the_user_name() {
        let mut v = vault();
        let id = v.put("https://e.example/", "an\na\u{0}", "pw", 1).unwrap();
        assert_eq!(v.find(id).unwrap().username, "ana");
    }

    const DAY: u64 = 24 * 3600 * 1000;
    const NOW: u64 = 400 * DAY;

    /// A password made at run time: a literal handed to `put` reads like a hard-coded one.
    fn secret(tag: &str) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(tag.as_bytes())
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect()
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

    #[test]
    fn a_removed_login_is_remembered_until_it_is_saved_again() {
        let mut v = vault();
        let id = v.put("https://e.example/", "ana", &secret("1"), 1).unwrap();
        v.remove(id, 50);
        assert_eq!(v.sync_removals().len(), 1);
        assert_eq!(
            (
                v.sync_removals()[0].origin.as_str(),
                v.sync_removals()[0].at
            ),
            ("https://e.example", 50)
        );
        v.remove(id, 60);
        assert_eq!(
            v.sync_removals()[0].at,
            50,
            "nothing to remove the second time"
        );
        v.put("https://e.example/", "ana", &secret("2"), 70)
            .unwrap();
        assert!(v.sync_removals().is_empty());
        // The removals are sealed with the logins and come back with them; an older file has none.
        let id = v.find(v.logins()[0].id).unwrap().id;
        v.remove(id, NOW);
        let again = Vault::open(&v.seal().unwrap(), "correct horse").unwrap();
        assert_eq!(again.sync_removals().len(), 1);
        let old = r#"{"logins":[],"never":[],"next_id":0}"#;
        assert!(serde_json::from_str::<Contents>(old)
            .unwrap()
            .removed
            .is_empty());
    }

    #[test]
    fn removals_are_forgotten_after_ninety_days() {
        let mut v = vault();
        let a = v.put("https://a.example/", "ana", &secret("1"), 1).unwrap();
        let b = v.put("https://b.example/", "ben", &secret("1"), 1).unwrap();
        v.remove(a, NOW - REMOVAL_LIFETIME_MS - 1);
        v.remove(b, NOW);
        assert_eq!(v.sync_removals().len(), 1);
        assert_eq!(v.sync_removals()[0].origin, "https://b.example");
    }

    #[test]
    fn a_login_from_another_device_arrives_once() {
        let mut v = vault();
        let mine = v
            .put("https://e.example/", "ana", &secret("mia"), NOW - 5 * DAY)
            .unwrap();
        let theirs = [
            login("https://e.example", "ana", "nueva", NOW - DAY),
            login("https://f.example", "ben", "pw", NOW - 2 * DAY),
            login("https://g.example", "eva", "vieja", NOW - 9 * DAY),
        ];
        let merged = v.merge_synced(&theirs, &[], NOW);
        assert_eq!(
            merged,
            LoginMerge {
                added: 2,
                updated: 1,
                removed: 0
            }
        );
        assert_eq!(v.logins().len(), 3);
        let ana = v.find(mine).unwrap();
        assert_eq!((ana.password.as_str(), ana.modified), ("nueva", NOW - DAY));
        // What is new gets an id of its own here.
        let ids: std::collections::HashSet<u64> = v.logins().iter().map(|l| l.id).collect();
        assert_eq!(ids.len(), 3);
        assert!(
            !v.merge_synced(&theirs, &[], NOW).changed(),
            "the same again changes nothing"
        );
        // An older copy does not take the place of a newer one.
        let stale = [login("https://e.example", "ana", "antigua", NOW - 3 * DAY)];
        assert!(!v.merge_synced(&stale, &[], NOW).changed());
        assert_eq!(v.find(mine).unwrap().password, "nueva");
    }

    #[test]
    fn two_devices_that_changed_at_once_end_with_the_same_password() {
        let (mut a, mut b) = (vault(), vault());
        a.put("https://e.example/", "ana", &secret("aaa"), NOW - DAY)
            .unwrap();
        b.put("https://e.example/", "ana", &secret("bbb"), NOW - DAY)
            .unwrap();
        let from_a = a.sync_logins();
        let from_b = b.sync_logins();
        a.merge_synced(&from_b, &[], NOW);
        b.merge_synced(&from_a, &[], NOW);
        assert_eq!(a.logins()[0].password, b.logins()[0].password);
    }

    #[test]
    fn a_removal_removes_what_was_not_changed_after_it() {
        let mut v = vault();
        v.put("https://a.example/", "ana", &secret("1"), NOW - 5 * DAY)
            .unwrap();
        v.put("https://b.example/", "ben", &secret("1"), NOW - DAY)
            .unwrap();
        let removals = [
            LoginRemoval {
                origin: "https://a.example".into(),
                username: "ana".into(),
                at: NOW - 2 * DAY,
            },
            LoginRemoval {
                origin: "https://b.example".into(),
                username: "ben".into(),
                at: NOW - 2 * DAY,
            },
            LoginRemoval {
                origin: "https://nada.example".into(),
                username: "eva".into(),
                at: NOW - 2 * DAY,
            },
        ];
        let merged = v.merge_synced(&[], &removals, NOW);
        assert_eq!(merged.removed, 1);
        assert_eq!(v.logins().len(), 1);
        assert_eq!(v.logins()[0].origin, "https://b.example");
        // A device that still has the removed login does not bring it back; one that changed
        // it after the removal does.
        assert!(v
            .sync_removals()
            .iter()
            .any(|r| r.origin == "https://a.example"));
        let old = [login("https://a.example", "ana", "1", NOW - 5 * DAY)];
        assert!(!v.merge_synced(&old, &[], NOW).changed());
        let later = [login("https://a.example", "ana", "2", NOW - DAY)];
        assert_eq!(v.merge_synced(&later, &[], NOW).added, 1);
    }

    #[test]
    fn what_a_device_sends_is_checked_as_if_typed() {
        let mut v = vault();
        let mut bad_totp = login("https://totp.example", "ana", "pw", 5);
        bad_totp.totp = "not base32 at all!".into();
        let mut good_totp = login("https://good.example", "ana", "pw", 5);
        good_totp.totp = "JBSWY3DPEHPK3PXP".into();
        let sent = [
            login("http://plain.example", "ana", "pw", 5),
            login("javascript:alert(1)", "ana", "pw", 5),
            login("https://empty.example", "ana", "", 5),
            login("https://long.example", "ana", &"x".repeat(MAX_FIELD + 1), 5),
            login("https://path.example/login", "ana", "pw", 5),
            login("http://localhost:8080", "ana", "pw", 5),
            bad_totp,
            good_totp,
            login("https://clean.example", "a\nna\u{0}", "pw", 5),
        ];
        let merged = v.merge_synced(&sent, &[], NOW);
        assert_eq!(merged.added, 3);
        let origins: Vec<&str> = v.logins().iter().map(|l| l.origin.as_str()).collect();
        assert!(origins.contains(&"http://localhost:8080"));
        assert!(origins.contains(&"https://good.example"));
        let clean = v
            .logins()
            .iter()
            .find(|l| l.origin == "https://clean.example");
        assert_eq!(clean.map(|l| l.username.as_str()), Some("ana"));
    }

    #[test]
    fn a_device_with_a_wrong_clock_cannot_make_a_login_unchangeable() {
        let mut v = vault();
        let far = NOW + 1000 * DAY;
        v.merge_synced(
            &[login("https://e.example", "ana", "futuro", far)],
            &[],
            NOW,
        );
        assert_eq!(v.logins()[0].modified, NOW);
        // A change made soon after still wins.
        let id = v.logins()[0].id;
        v.put("https://e.example/", "ana", &secret("ahora"), NOW + 5)
            .unwrap();
        assert_eq!(v.find(id).unwrap().password, secret("ahora"));
        // And a removal from the future counts as now.
        let removal = [LoginRemoval {
            origin: "https://e.example".into(),
            username: "ana".into(),
            at: far,
        }];
        assert_eq!(v.merge_synced(&[], &removal, NOW + 10).removed, 1);
        assert_eq!(v.sync_removals()[0].at, NOW + 10);
    }

    #[test]
    fn the_vault_never_holds_more_logins_than_its_limit_from_a_device() {
        let mut v = vault();
        let many: Vec<SyncLogin> = (0..MAX_LOGINS + 50)
            .map(|n| login(&format!("https://s{n}.example"), "u", "p", 5))
            .collect();
        let merged = v.merge_synced(&many, &[], NOW);
        assert_eq!(merged.added, MAX_LOGINS);
        assert_eq!(v.logins().len(), MAX_LOGINS);
    }

    #[test]
    fn a_login_for_sync_never_shows_its_password_when_printed() {
        let l = login("https://e.example", "ana", "muy-secreta", 5);
        let shown = format!("{l:?}");
        assert!(
            !shown.contains("muy-secreta") && !shown.contains("ana"),
            "{shown}"
        );
    }
}

//! The key that seals what Brújula puts in the user's cloud, and the sealed files themselves.
//! The cloud only ever holds what this module wrote: it cannot read an address, a title or a
//! visit, and it cannot change or swap a file without the next reader noticing.
//!
//! - Everything is sealed under a random 256-bit **data key**. It never leaves a device in the
//!   clear: the cloud folder holds it wrapped (`keys.json`) under a key made from the user's
//!   sync phrase with Argon2id (64 MiB, 3 passes), so a new device needs the phrase and nothing
//!   else. Changing the phrase wraps the same data key again; no file is sealed twice.
//! - A file is XChaCha20-Poly1305 under a key of its own kind (HKDF-SHA256 of the data key and
//!   the category), with a fresh random nonce each time it is written. The device and the
//!   category are authenticated with it, so a file renamed to pass for another device's, or
//!   for another kind of data, fails to open.
//! - Each file says which data key sealed it (an id derived from the key, not a secret), so a
//!   file of another key (the key was replaced on another device) is told apart from a damaged
//!   one.
//! - Keys and phrases are wiped from memory when they are dropped.
//!
//! What the cloud still sees: the names of the files (device ids are random), their sizes and
//! when they change.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// The wrapped data key, in the folder the devices share.
pub const KEY_FILE: &str = "keys.json";
/// A key file bigger than this is not read.
pub const MAX_KEY_FILE_BYTES: u64 = 16 * 1024;
/// A sync phrase is guessed offline by whoever holds the cloud folder, so it is longer than a
/// password typed every day.
pub const MIN_PHRASE: usize = 12;
const MAX_PHRASE: usize = 1024;

const FORMAT: u32 = 1;
/// Argon2id cost: memory in KiB, passes, lanes.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;
/// Ceilings for the cost read from a key file, so a crafted one cannot make a try take minutes
/// or gigabytes.
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_PASSES: u32 = 10;
/// How many wraps of a key file are tried: each one costs a run of Argon2id.
const MAX_WRAPS: usize = 4;
const WRAP_PHRASE: &str = "phrase";
const WRAP_CONTEXT: &[u8] = b"brujula-sync-keys-v1";

/// A sealed file starts with these bytes, then the id of the key, the nonce and the sealed text.
const MAGIC: &[u8; 8] = b"BRJSYNC1";
const ID_LEN: usize = 8;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = MAGIC.len() + ID_LEN + NONCE_LEN;
/// The data key is already a uniformly random 256-bit key, so HKDF needs no salt (RFC 5869,
/// 3.1); what keeps the subkeys apart is the text each is made for.
const KDF_CONTEXT: &str = "brujula-sync-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// Wrong phrase, or the key file was changed.
    Phrase,
    /// Not a key file, or one from a newer version.
    Format,
    /// The phrase is too short.
    Weak,
    /// The system could not provide random bytes.
    Random,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Phrase => "frase de sincronización incorrecta",
            Self::Format => "el archivo de claves de la nube no es válido",
            Self::Weak => "la frase debe tener al menos 12 caracteres",
            Self::Random => "el sistema no pudo generar datos aleatorios",
        })
    }
}

/// Why a file in the cloud folder was not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// Not a file this module sealed.
    NotSealed,
    /// Sealed under another data key.
    OtherKey,
    /// Changed, cut short, or moved from another device or category.
    Damaged,
}

type HmacSha256 = Hmac<Sha256>;

fn hmac(key: &[u8], parts: &[&[u8]]) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| KeyError::Format)?;
    for part in parts {
        mac.update(part);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&mac.finalize().into_bytes());
    Ok(out)
}

/// HKDF-SHA256 (RFC 5869): fills `out` from `secret`.
fn hkdf(secret: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) -> Result<(), KeyError> {
    if out.len() > 255 * 32 {
        return Err(KeyError::Format);
    }
    let prk = hmac(salt, &[secret])?;
    let mut previous = Zeroizing::new(Vec::new());
    for (counter, chunk) in (1u8..).zip(out.chunks_mut(32)) {
        let block = hmac(&*prk, &[&previous, info, &[counter]])?;
        chunk.copy_from_slice(&block[..chunk.len()]);
        *previous = block.to_vec();
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A phrase as it is used: the same text typed on another keyboard or system (composed or
/// decomposed accents, a space left at the end) makes the same key.
pub fn normalize(phrase: &str) -> Zeroizing<String> {
    Zeroizing::new(phrase.trim().nfkc().collect())
}

fn derive(
    phrase: &str,
    salt: &[u8],
    memory: u32,
    passes: u32,
    lanes: u32,
) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    if memory > MAX_MEMORY_KIB || passes > MAX_PASSES || lanes == 0 || lanes > 8 {
        return Err(KeyError::Format);
    }
    let params = Params::new(memory, passes, lanes, Some(32)).map_err(|_| KeyError::Format)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(normalize(phrase).as_bytes(), salt, &mut *key)
        .map_err(|_| KeyError::Format)?;
    Ok(key)
}

/// The key every file of one user is sealed under.
#[derive(Clone)]
pub struct DataKey {
    key: Zeroizing<[u8; 32]>,
    id: [u8; ID_LEN],
}

impl std::fmt::Debug for DataKey {
    /// Never the key: only which one it is.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DataKey({})", self.id())
    }
}

impl DataKey {
    fn from_bytes(key: Zeroizing<[u8; 32]>) -> Result<Self, KeyError> {
        let mut id = [0u8; ID_LEN];
        hkdf(
            &*key,
            &[],
            format!("{KDF_CONTEXT}/key-id").as_bytes(),
            &mut id,
        )?;
        Ok(Self { key, id })
    }

    /// A new random key.
    pub fn generate() -> Result<Self, KeyError> {
        let key = Zeroizing::new(<[u8; 32]>::try_generate().map_err(|_| KeyError::Random)?);
        Self::from_bytes(key)
    }

    /// Which key this is: made from the key, tells nothing about it, and is the same on every
    /// device that holds it.
    pub fn id(&self) -> String {
        hex(&self.id)
    }

    /// The key as one printable word, for the system keyring.
    pub fn export(&self) -> Zeroizing<String> {
        Zeroizing::new(B64.encode(*self.key))
    }

    /// The key [`DataKey::export`] gave.
    pub fn import(text: &str) -> Option<Self> {
        let bytes = Zeroizing::new(B64.decode(text.trim()).ok()?);
        let key = Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
        Self::from_bytes(key).ok()
    }

    fn cipher(&self, category: &str) -> Result<XChaCha20Poly1305, KeyError> {
        let mut sub = Zeroizing::new([0u8; 32]);
        let info = format!("{KDF_CONTEXT}/file/{category}");
        hkdf(&*self.key, &[], info.as_bytes(), &mut *sub)?;
        Ok(XChaCha20Poly1305::new((&*sub).into()))
    }

    /// What is authenticated with a file besides its text: whose it is and what it holds.
    fn bound(&self, device: &str, category: &str) -> Vec<u8> {
        let mut aad = Vec::with_capacity(MAGIC.len() + ID_LEN + 1 + device.len() + category.len());
        aad.extend_from_slice(MAGIC);
        aad.extend_from_slice(&self.id);
        aad.push(u8::try_from(device.len()).unwrap_or(u8::MAX));
        aad.extend_from_slice(device.as_bytes());
        aad.extend_from_slice(category.as_bytes());
        aad
    }

    /// The bytes to write for `device`'s file of `category`.
    pub fn seal(&self, device: &str, category: &str, plain: &[u8]) -> Result<Vec<u8>, KeyError> {
        let nonce = XNonce::try_generate().map_err(|_| KeyError::Random)?;
        let sealed = self
            .cipher(category)?
            .encrypt(
                &nonce,
                Payload {
                    msg: plain,
                    aad: &self.bound(device, category),
                },
            )
            .map_err(|_| KeyError::Format)?;
        let mut file = Vec::with_capacity(HEADER_LEN + sealed.len());
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&self.id);
        file.extend_from_slice(&nonce);
        file.extend_from_slice(&sealed);
        Ok(file)
    }

    /// Opens what [`DataKey::seal`] wrote for the same device and category.
    pub fn open(
        &self,
        device: &str,
        category: &str,
        file: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, OpenError> {
        if file.len() < HEADER_LEN + TAG_LEN || !file.starts_with(MAGIC) {
            return Err(OpenError::NotSealed);
        }
        let (id, rest) = file[MAGIC.len()..].split_at(ID_LEN);
        if id != self.id {
            return Err(OpenError::OtherKey);
        }
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| OpenError::Damaged)?;
        self.cipher(category)
            .map_err(|_| OpenError::Damaged)?
            .decrypt(
                &nonce,
                Payload {
                    msg: sealed,
                    aad: &self.bound(device, category),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| OpenError::Damaged)
    }
}

#[derive(Serialize, Deserialize)]
struct Wrap {
    kind: String,
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    nonce: String,
    data: String,
}

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    /// Id of the key inside, so a device that holds a key knows whether this file is about it.
    id: String,
    wraps: Vec<Wrap>,
}

/// A key file read and checked, not yet opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFile {
    id: String,
    wraps: Vec<ParsedWrap>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedWrap {
    memory: u32,
    passes: u32,
    lanes: u32,
    salt: [u8; 16],
    nonce: [u8; NONCE_LEN],
    data: Vec<u8>,
}

fn wrap_bound(id: &str) -> Vec<u8> {
    [WRAP_CONTEXT, id.as_bytes()].concat()
}

impl KeyFile {
    /// The text of a key file that gives `key` to whoever knows `phrase`.
    pub fn wrap(key: &DataKey, phrase: &str) -> Result<String, KeyError> {
        Self::wrap_with(key, phrase, MEMORY_KIB, PASSES, LANES)
    }

    fn wrap_with(
        key: &DataKey,
        phrase: &str,
        memory: u32,
        passes: u32,
        lanes: u32,
    ) -> Result<String, KeyError> {
        let phrase = normalize(phrase);
        let length = phrase.chars().count();
        if length < MIN_PHRASE {
            return Err(KeyError::Weak);
        }
        if length > MAX_PHRASE {
            return Err(KeyError::Format);
        }
        let salt = <[u8; 16]>::try_generate().map_err(|_| KeyError::Random)?;
        let nonce = XNonce::try_generate().map_err(|_| KeyError::Random)?;
        let kek = derive(&phrase, &salt, memory, passes, lanes)?;
        let id = key.id();
        let data = XChaCha20Poly1305::new((&*kek).into())
            .encrypt(
                &nonce,
                Payload {
                    msg: key.key.as_slice(),
                    aad: &wrap_bound(&id),
                },
            )
            .map_err(|_| KeyError::Format)?;
        serde_json::to_string(&File {
            v: FORMAT,
            id,
            wraps: vec![Wrap {
                kind: WRAP_PHRASE.to_owned(),
                memory,
                passes,
                lanes,
                salt: B64.encode(salt),
                nonce: B64.encode(nonce),
                data: B64.encode(data),
            }],
        })
        .map_err(|_| KeyError::Format)
    }

    /// Reads a key file. It comes from a place other programs write to, so nothing in it is
    /// believed until a phrase opens it.
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        let file: File = serde_json::from_str(text).map_err(|_| KeyError::Format)?;
        let id_ok = file.id.len() == ID_LEN * 2
            && file
                .id
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        if file.v != FORMAT || !id_ok {
            return Err(KeyError::Format);
        }
        let wraps: Vec<ParsedWrap> = file
            .wraps
            .iter()
            .filter(|w| w.kind == WRAP_PHRASE)
            .take(MAX_WRAPS)
            .filter_map(|w| {
                Some(ParsedWrap {
                    memory: w.memory,
                    passes: w.passes,
                    lanes: w.lanes,
                    salt: B64.decode(&w.salt).ok()?.try_into().ok()?,
                    nonce: B64.decode(&w.nonce).ok()?.try_into().ok()?,
                    data: B64.decode(&w.data).ok()?,
                })
            })
            .collect();
        if wraps.is_empty() {
            return Err(KeyError::Format);
        }
        Ok(Self { id: file.id, wraps })
    }

    /// Id of the key this file gives.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The data key, for the right phrase. A file that was changed (another id, other costs,
    /// other bytes) is `Phrase`, as a wrong phrase is.
    pub fn unlock(&self, phrase: &str) -> Result<DataKey, KeyError> {
        let mut failure = KeyError::Phrase;
        for w in &self.wraps {
            let kek = match derive(phrase, &w.salt, w.memory, w.passes, w.lanes) {
                Ok(kek) => kek,
                Err(e) => {
                    failure = e;
                    continue;
                }
            };
            let opened = XChaCha20Poly1305::new((&*kek).into()).decrypt(
                &XNonce::from(w.nonce),
                Payload {
                    msg: w.data.as_slice(),
                    aad: &wrap_bound(&self.id),
                },
            );
            let Ok(bytes) = opened.map(Zeroizing::new) else {
                failure = KeyError::Phrase;
                continue;
            };
            let Ok(raw) = <[u8; 32]>::try_from(bytes.as_slice()) else {
                continue;
            };
            let key = DataKey::from_bytes(Zeroizing::new(raw))?;
            if key.id() == self.id {
                return Ok(key);
            }
        }
        Err(failure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: &str = "aaaaaaaaaaaaaaaa";
    const PHRASE: &str = "caballo correcto grapa";

    /// A key file with a cost small enough for a test.
    fn quick(key: &DataKey, phrase: &str) -> String {
        KeyFile::wrap_with(key, phrase, 64, 1, 1).unwrap()
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn hkdf_gives_the_bytes_of_the_rfc() {
        // RFC 5869, test case 1.
        let mut out = [0u8; 42];
        hkdf(
            &[0x0b; 22],
            &unhex("000102030405060708090a0b0c"),
            &unhex("f0f1f2f3f4f5f6f7f8f9"),
            &mut out,
        )
        .unwrap();
        assert_eq!(
            hex(&out),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    #[test]
    fn a_file_opens_only_for_its_key_device_and_category() {
        let key = DataKey::generate().unwrap();
        let file = key.seal(DEVICE, "tabs", b"hola").unwrap();
        assert_eq!(key.open(DEVICE, "tabs", &file).unwrap().as_slice(), b"hola");
        // Another device's name, another category, another key.
        assert_eq!(
            key.open("bbbbbbbbbbbbbbbb", "tabs", &file),
            Err(OpenError::Damaged)
        );
        assert_eq!(key.open(DEVICE, "history", &file), Err(OpenError::Damaged));
        let other = DataKey::generate().unwrap();
        assert_eq!(other.open(DEVICE, "tabs", &file), Err(OpenError::OtherKey));
    }

    #[test]
    fn every_category_has_a_key_of_its_own() {
        let key = DataKey::generate().unwrap();
        let file = key.seal(DEVICE, "tabs", b"hola").unwrap();
        // The same bytes, claimed for another category with the right bound data, still fail:
        // the subkeys differ, not only the authenticated text.
        let mut sub = [[0u8; 32]; 2];
        for (out, category) in sub.iter_mut().zip(["tabs", "history"]) {
            let info = format!("{KDF_CONTEXT}/file/{category}");
            hkdf(&*key.key, &[], info.as_bytes(), out).unwrap();
        }
        assert_ne!(sub[0], sub[1]);
        assert_ne!(
            &sub[0][..ID_LEN],
            &key.id[..],
            "the id is not a piece of a file key"
        );
        assert!(key.open(DEVICE, "tabs", &file).is_ok());
    }

    #[test]
    fn the_text_is_not_in_the_file_and_no_two_files_are_alike() {
        let key = DataKey::generate().unwrap();
        let plain = b"https://secreto.example/pagina";
        let one = key.seal(DEVICE, "history", plain).unwrap();
        let two = key.seal(DEVICE, "history", plain).unwrap();
        assert_ne!(one, two, "a fresh nonce each time");
        assert!(!one.windows(7).any(|w| w == b"secreto"));
        assert_eq!(one.len(), HEADER_LEN + plain.len() + TAG_LEN);
    }

    #[test]
    fn a_changed_or_cut_file_does_not_open() {
        let key = DataKey::generate().unwrap();
        let file = key.seal(DEVICE, "tabs", b"hola a todos").unwrap();
        for at in [HEADER_LEN, file.len() - 1, MAGIC.len() + ID_LEN] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert_eq!(key.open(DEVICE, "tabs", &bad), Err(OpenError::Damaged));
        }
        let mut other_key = file.clone();
        other_key[MAGIC.len()] ^= 1;
        assert_eq!(
            key.open(DEVICE, "tabs", &other_key),
            Err(OpenError::OtherKey)
        );
        assert_eq!(
            key.open(DEVICE, "tabs", &file[..HEADER_LEN + TAG_LEN - 1]),
            Err(OpenError::NotSealed)
        );
        assert_eq!(
            key.open(DEVICE, "tabs", &file[..file.len() - 1]),
            Err(OpenError::Damaged)
        );
        assert_eq!(
            key.open(DEVICE, "tabs", b"{\"version\":1}"),
            Err(OpenError::NotSealed)
        );
        assert_eq!(key.open(DEVICE, "tabs", b""), Err(OpenError::NotSealed));
    }

    #[test]
    fn the_phrase_gives_the_key_back_and_a_wrong_one_does_not() {
        let key = DataKey::generate().unwrap();
        let text = quick(&key, PHRASE);
        assert!(!text.contains(key.export().as_str()));
        let file = KeyFile::parse(&text).unwrap();
        assert_eq!(file.id(), key.id());
        let again = file.unlock(PHRASE).unwrap();
        assert_eq!(again.export(), key.export());
        assert_eq!(again.id(), key.id());
        assert_eq!(
            file.unlock("caballo correcto grapA").unwrap_err(),
            KeyError::Phrase
        );
        assert_eq!(file.unlock("").unwrap_err(), KeyError::Phrase);
    }

    #[test]
    fn the_same_phrase_typed_another_way_is_the_same_phrase() {
        let key = DataKey::generate().unwrap();
        // Composed «ñ» and «ó» when it was made; decomposed and with spaces around when typed.
        let file = KeyFile::parse(&quick(&key, "mañana será otro día")).unwrap();
        let typed = "  man\u{303}ana sera\u{301} otro di\u{301}a \n";
        assert_eq!(file.unlock(typed).unwrap().id(), key.id());
    }

    #[test]
    fn a_short_phrase_is_refused() {
        let key = DataKey::generate().unwrap();
        assert_eq!(KeyFile::wrap(&key, "corta").unwrap_err(), KeyError::Weak);
        assert_eq!(
            KeyFile::wrap(&key, "   once chars   ").unwrap_err(),
            KeyError::Weak,
            "spaces around do not count"
        );
        assert_eq!(
            KeyFile::wrap_with(&key, &"a".repeat(MAX_PHRASE + 1), 64, 1, 1).unwrap_err(),
            KeyError::Format
        );
    }

    #[test]
    fn a_new_phrase_wraps_the_same_key() {
        let key = DataKey::generate().unwrap();
        let old = KeyFile::parse(&quick(&key, PHRASE)).unwrap();
        let new = KeyFile::parse(&quick(&key, "otra frase distinta")).unwrap();
        assert_eq!(old.id(), new.id());
        assert_eq!(new.unlock(PHRASE).unwrap_err(), KeyError::Phrase);
        let again = new.unlock("otra frase distinta").unwrap();
        // What was sealed before the change still opens.
        let file = key.seal(DEVICE, "tabs", b"x").unwrap();
        assert!(again.open(DEVICE, "tabs", &file).is_ok());
    }

    #[test]
    fn a_key_file_that_was_changed_is_a_wrong_phrase() {
        let key = DataKey::generate().unwrap();
        let text = quick(&key, PHRASE);
        // Another id: the wrap is bound to the one it was made with.
        let other = DataKey::generate().unwrap();
        let swapped = text.replace(&key.id(), &other.id());
        assert_eq!(
            KeyFile::parse(&swapped)
                .unwrap()
                .unlock(PHRASE)
                .unwrap_err(),
            KeyError::Phrase
        );
        // Another cost.
        let cheaper = text.replace("\"passes\":1", "\"passes\":2");
        assert_ne!(cheaper, text);
        assert_eq!(
            KeyFile::parse(&cheaper)
                .unwrap()
                .unlock(PHRASE)
                .unwrap_err(),
            KeyError::Phrase
        );
    }

    #[test]
    fn what_is_not_a_key_file_is_refused() {
        let key = DataKey::generate().unwrap();
        let text = quick(&key, PHRASE);
        for bad in [
            "",
            "garbage",
            "{}",
            r#"{"v":1,"id":"00","wraps":[]}"#,
            r#"{"v":1,"id":"0011223344556677","wraps":[]}"#,
            r#"{"v":1,"id":"../../../etc/pw","wraps":[]}"#,
            &text.replace("\"v\":1", "\"v\":2"),
            &text.replace("\"kind\":\"phrase\"", "\"kind\":\"other\""),
        ] {
            assert_eq!(KeyFile::parse(bad).unwrap_err(), KeyError::Format, "{bad}");
        }
        // A cost no device should pay is refused without being tried.
        let huge = text.replace("\"memory\":64", "\"memory\":4000000");
        assert_eq!(
            KeyFile::parse(&huge).unwrap().unlock(PHRASE).unwrap_err(),
            KeyError::Format
        );
    }

    #[test]
    fn the_key_goes_to_the_keyring_as_one_word_and_comes_back() {
        let key = DataKey::generate().unwrap();
        let word = key.export();
        assert!(word.chars().all(|c| c.is_ascii_graphic()));
        let back = DataKey::import(&format!("{}\n", word.as_str())).unwrap();
        assert_eq!(back.id(), key.id());
        assert_eq!(back.export(), word);
        assert!(DataKey::import("not a key").is_none());
        assert!(DataKey::import(&B64.encode([1u8; 31])).is_none());
        assert_eq!(format!("{key:?}"), format!("DataKey({})", key.id()));
    }

    #[test]
    fn the_real_cost_opens_too() {
        let key = DataKey::generate().unwrap();
        let file = KeyFile::parse(&KeyFile::wrap(&key, PHRASE).unwrap()).unwrap();
        assert_eq!(file.unlock(PHRASE).unwrap().id(), key.id());
    }
}

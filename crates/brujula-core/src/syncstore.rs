// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where the sync files live: a folder the system has mounted (`DirStore`), or a WebDAV server
//! (`webdav`). The sync (`sync`) only needs these few operations, so it does not know which one it
//! is using. Nothing in a store is trusted: names, sizes and contents are checked by the caller.

use std::path::{Path, PathBuf};

/// Name of the folder inside the cloud account.
pub const FOLDER: &str = "Brujula";
/// A listing longer than this is cut: the folder of one user holds a few dozen files.
pub const MAX_ENTRIES: usize = 2000;

/// A regular file of the sync folder, as the listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub len: u64,
    /// Changes whenever the file does (its date, or the server's tag); empty if there is none.
    pub version: String,
}

/// The sync folder of one account.
pub trait Store {
    /// Whether the folder is there.
    fn exists(&self) -> Result<bool, String>;
    /// Makes the folder if it is not there.
    fn ensure(&self) -> Result<(), String>;
    /// The regular files in it (never links or folders), at most [`MAX_ENTRIES`].
    fn list(&self) -> Result<Vec<Entry>, String>;
    /// A file, or `None` when it is not there. A file bigger than `max` is an error.
    fn read(&self, name: &str, max: u64) -> Result<Option<Vec<u8>>, String>;
    /// Writes a file, replacing the one there was.
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// Writes a file only if there is none; `false` when there already was one.
    fn put_new(&self, name: &str, bytes: &[u8]) -> Result<bool, String>;
    /// Removes a file; one that is not there is fine.
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// A name that is one plain file name: what the sync ever writes or reads.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// `<account folder>/Brujula` on a drive the system mounted (or a folder a sync client keeps).
pub struct DirStore {
    account: PathBuf,
}

impl DirStore {
    pub fn new(account_dir: &Path) -> Self {
        Self {
            account: account_dir.to_path_buf(),
        }
    }

    /// `<account folder>/Brujula`, which must be a real folder. The account folder must already
    /// exist (it is the mount), and is never created here.
    fn dir(&self, create: bool) -> Result<Option<PathBuf>, String> {
        if !std::fs::metadata(&self.account).is_ok_and(|m| m.is_dir()) {
            return Err("la carpeta de la nube no existe".to_owned());
        }
        let dir = self.account.join(FOLDER);
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => Ok(Some(dir)),
            Ok(_) => Err(format!("«{FOLDER}» no es una carpeta")),
            Err(_) if create => std::fs::create_dir(&dir)
                .map(|()| Some(dir))
                .map_err(|e| format!("no se pudo crear «{FOLDER}»: {e}")),
            Err(_) => Ok(None),
        }
    }

    fn here(&self) -> Result<PathBuf, String> {
        self.dir(false)?
            .ok_or_else(|| format!("no existe «{FOLDER}»"))
    }
}

fn wrote(e: std::io::Error) -> String {
    format!("no se pudo escribir: {e}")
}

fn version_of(meta: &std::fs::Metadata) -> String {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_default()
}

impl Store for DirStore {
    fn exists(&self) -> Result<bool, String> {
        Ok(self.dir(false)?.is_some())
    }

    fn ensure(&self) -> Result<(), String> {
        self.dir(true).map(|_| ())
    }

    fn list(&self) -> Result<Vec<Entry>, String> {
        let dir = self.here()?;
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("no se pudo leer: {e}"))?;
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            found.push(Entry {
                name,
                len: meta.len(),
                version: version_of(&meta),
            });
            if found.len() >= MAX_ENTRIES {
                break;
            }
        }
        Ok(found)
    }

    fn read(&self, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        let path = self.here()?.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(_) => Ok(None),
            Ok(m) if !m.is_file() || m.len() > max => {
                Err(format!("el archivo «{name}» de la nube no es válido"))
            }
            Ok(_) => std::fs::read(&path)
                .map(Some)
                .map_err(|e| format!("no se pudo leer: {e}")),
        }
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        let dir = self.dir(true)?.ok_or("no se pudo crear la carpeta")?;
        let tmp = dir.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, bytes).map_err(wrote)?;
        std::fs::rename(&tmp, dir.join(name)).map_err(wrote)
    }

    fn put_new(&self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        use std::io::Write as _;
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        let dir = self.dir(true)?.ok_or("no se pudo crear la carpeta")?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))
        {
            Ok(mut file) => file.write_all(bytes).map(|()| true).map_err(wrote),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(wrote(e)),
        }
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        let path = self.here()?.join(name);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            std::fs::remove_file(&path).map_err(|e| format!("no se pudo borrar: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("brujula-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_plain_names_are_accepted() {
        assert!(plain_name("aaaaaaaaaaaaaaaa.tabs.brjs"));
        assert!(plain_name("keys.json"));
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a b",
            "../x",
            "x\n",
            &"a".repeat(200),
        ] {
            assert!(!plain_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_folder_store_writes_reads_lists_and_deletes() {
        let cloud = scratch("dir");
        let store = DirStore::new(&cloud);
        assert_eq!(store.exists(), Ok(false));
        store.ensure().unwrap();
        assert_eq!(store.exists(), Ok(true));
        store.put("one.brjs", b"first").unwrap();
        store.put("one.brjs", b"second").unwrap();
        assert_eq!(store.read("one.brjs", 100).unwrap().unwrap(), b"second");
        assert_eq!(store.read("nothing.brjs", 100), Ok(None));
        assert!(store.read("one.brjs", 3).is_err(), "bigger than allowed");
        assert_eq!(store.put_new("new.brjs", b"a"), Ok(true));
        assert_eq!(store.put_new("new.brjs", b"b"), Ok(false));
        assert_eq!(store.read("new.brjs", 100).unwrap().unwrap(), b"a");
        let mut names: Vec<String> = store.list().unwrap().into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["new.brjs", "one.brjs"], "no temporary files");
        store.delete("one.brjs").unwrap();
        store.delete("one.brjs").unwrap();
        assert_eq!(store.read("one.brjs", 100), Ok(None));
        assert!(store.put("../escape", b"x").is_err());
        assert!(store.read("a/b", 1).is_err());
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[test]
    fn a_missing_account_folder_is_never_created() {
        let cloud = scratch("missing");
        let gone = cloud.join("Nube-desconectada");
        let store = DirStore::new(&gone);
        assert!(store.exists().is_err());
        assert!(store.ensure().is_err());
        assert!(store.put("a.brjs", b"x").is_err());
        assert!(!gone.exists());
        let _ = std::fs::remove_dir_all(cloud);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_neither_listed_nor_read_nor_followed() {
        let cloud = scratch("links");
        let store = DirStore::new(&cloud);
        store.ensure().unwrap();
        let secret = cloud.join("outside.txt");
        std::fs::write(&secret, "private").unwrap();
        std::os::unix::fs::symlink(&secret, cloud.join(FOLDER).join("link.brjs")).unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(store.read("link.brjs", 100).is_err());
        store.delete("link.brjs").unwrap();
        assert!(cloud.join(FOLDER).join("link.brjs").exists(), "left alone");
        let _ = std::fs::remove_dir_all(cloud);
    }
}

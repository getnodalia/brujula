// SPDX-License-Identifier: AGPL-3.0-or-later
//! An rclone remote (`name:folder`) as the sync folder, with no mount: every operation runs the
//! user's `rclone`, which holds the accounts and their tokens. Brújula stores none.
//!
//! Only remotes rclone already has configured are accepted. rclone's "connection strings"
//! (`:backend:`, `name,option=…:`) are refused: an option such as the program that SFTP runs
//! must never come from a setting.

use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::syncstore::{plain_name, Entry, Store, FOLDER, MAX_ENTRIES};

const MAX_REMOTE: usize = 512;
const MAX_LISTING_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REMOTES_BYTES: u64 = 64 * 1024;
/// rclone's exit codes for a folder or a file that is not there.
const NOT_FOUND: [i32; 2] = [3, 4];
/// So a dead network ends a command, and nothing waits for a password nobody can type.
const LIMITS: &[&str] = &[
    "--ask-password=false",
    "--contimeout=15s",
    "--timeout=30s",
    "--retries=1",
    "--low-level-retries=2",
];

/// Checks `name:folder` as the user typed it and gives it back without a trailing slash.
pub fn parse_remote(text: &str) -> Result<String, String> {
    let text = text.trim();
    let wrong = || "escribe un remoto de rclone, como «nube:Carpeta»".to_owned();
    if text.len() > MAX_REMOTE || text.chars().any(char::is_control) {
        return Err(wrong());
    }
    let (name, path) = text.split_once(':').ok_or_else(wrong)?;
    let named = name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' '));
    if !named {
        return Err(wrong());
    }
    if path.split('/').any(|part| part == "..") {
        return Err("la carpeta del remoto no puede llevar «..»".to_owned());
    }
    let path = if path == "/" {
        path
    } else {
        path.trim_end_matches('/')
    };
    Ok(format!("{name}:{path}"))
}

/// What a command said.
struct Ran {
    code: Option<i32>,
    out: Vec<u8>,
    err: String,
}

/// Runs `program` with `args` and [`LIMITS`], giving it `input`, reading at most `max` bytes of
/// what it prints.
fn run(program: &str, args: &[&str], input: Option<&[u8]>, max: u64) -> Result<Ran, String> {
    let mut child = Command::new(program)
        .args(args)
        .args(LIMITS)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "no está instalado rclone".to_owned()
            } else {
                format!("no se pudo ejecutar rclone: {e}")
            }
        })?;
    // Its complaints are read aside, so a long one cannot block it.
    let mut complaints = child.stderr.take();
    let listener = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(pipe) = complaints.as_mut() {
            let _ = pipe.by_ref().take(64 * 1024).read_to_end(&mut text);
            let _ = std::io::copy(pipe, &mut std::io::sink());
        }
        String::from_utf8_lossy(&text).into_owned()
    });
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // A command that ends early says why in its exit code.
        let _ = stdin.write_all(input);
    }
    let mut out = Vec::new();
    let read = child.stdout.take().map_or(Ok(0), |s| {
        s.take(max.saturating_add(1)).read_to_end(&mut out)
    });
    let too_long = out.len() as u64 > max;
    if too_long || read.is_err() {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|e| format!("no se pudo ejecutar rclone: {e}"))?;
    let err = listener.join().unwrap_or_default();
    if too_long {
        return Err("rclone respondió demasiado".to_owned());
    }
    read.map_err(|e| format!("no se pudo leer de rclone: {e}"))?;
    Ok(Ran {
        code: status.code(),
        out,
        err,
    })
}

/// The last line of what rclone complained about, short enough to show.
fn explain(ran: &Ran) -> String {
    let line = ran
        .err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("sin detalles");
    let line: String = undated(line).chars().take(200).collect();
    format!("rclone falló: {line}")
}

/// A log line of rclone without the date and time it starts with.
fn undated(line: &str) -> &str {
    let mut words = line.splitn(3, ' ');
    match (words.next(), words.next(), words.next()) {
        (Some(day), Some(time), Some(rest))
            if day.len() == 10
                && day.matches('/').count() == 2
                && time.matches(':').count() == 2 =>
        {
            rest
        }
        _ => line,
    }
}

/// The remotes `program` has configured, as `name:`.
pub fn list_remotes(program: &str) -> Result<Vec<String>, String> {
    let ran = run(program, &["listremotes"], None, MAX_REMOTES_BYTES)?;
    if ran.code != Some(0) {
        return Err(explain(&ran));
    }
    Ok(String::from_utf8_lossy(&ran.out)
        .lines()
        .map(str::trim)
        .filter(|l| parse_remote(l).is_ok())
        .map(str::to_owned)
        .take(50)
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Listed {
    name: String,
    size: i64,
    #[serde(default)]
    mod_time: String,
    #[serde(default)]
    is_dir: bool,
}

/// The sync folder of an rclone remote: `<remote>/Brujula`.
pub struct Rclone {
    program: String,
    folder: String,
}

impl Rclone {
    /// `program` is `rclone` but for the tests.
    pub fn new(program: &str, remote: &str) -> Result<Self, String> {
        let remote = parse_remote(remote)?;
        let folder = if remote.ends_with(':') || remote.ends_with('/') {
            format!("{remote}{FOLDER}")
        } else {
            format!("{remote}/{FOLDER}")
        };
        Ok(Self {
            program: program.to_owned(),
            folder,
        })
    }

    fn file(&self, name: &str) -> Result<String, String> {
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        Ok(format!("{}/{name}", self.folder))
    }

    fn run(&self, args: &[&str], input: Option<&[u8]>, max: u64) -> Result<Ran, String> {
        run(&self.program, args, input, max)
    }

    /// The listing of the folder, `None` when it is not there.
    fn listing(&self) -> Result<Option<Vec<Listed>>, String> {
        let ran = self.run(
            &["lsjson", "--files-only", "--no-mimetype", &self.folder],
            None,
            MAX_LISTING_BYTES,
        )?;
        match ran.code {
            Some(0) => serde_json::from_slice(&ran.out)
                .map(Some)
                .map_err(|_| "la respuesta de rclone no es válida".to_owned()),
            Some(c) if NOT_FOUND.contains(&c) => Ok(None),
            _ => Err(explain(&ran)),
        }
    }

    fn has(&self, name: &str) -> Result<bool, String> {
        Ok(self.list()?.iter().any(|e| e.name == name))
    }
}

impl Store for Rclone {
    fn exists(&self) -> Result<bool, String> {
        Ok(self.listing()?.is_some())
    }

    fn ensure(&self) -> Result<(), String> {
        let ran = self.run(&["mkdir", &self.folder], None, MAX_REMOTES_BYTES)?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(explain(&ran))
        }
    }

    fn list(&self) -> Result<Vec<Entry>, String> {
        Ok(self
            .listing()?
            .unwrap_or_default()
            .into_iter()
            .filter(|l| !l.is_dir && plain_name(&l.name))
            .take(MAX_ENTRIES)
            .map(|l| Entry {
                name: l.name,
                len: u64::try_from(l.size).unwrap_or(u64::MAX),
                version: l.mod_time,
            })
            .collect())
    }

    fn read(&self, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
        let path = self.file(name)?;
        let count = max.saturating_add(1).to_string();
        let ran = self.run(&["cat", "--count", &count, &path], None, max)?;
        match ran.code {
            // On object stores (S3, B2…) a file that is not there can read as an empty one.
            // None of the sync's files is ever empty, so the listing decides.
            Some(0) if ran.out.is_empty() && !self.has(name)? => Ok(None),
            Some(0) => Ok(Some(ran.out)),
            Some(c) if NOT_FOUND.contains(&c) => Ok(None),
            _ => Err(explain(&ran)),
        }
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.file(name)?;
        let ran = self.run(&["rcat", &path], Some(bytes), MAX_REMOTES_BYTES)?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(explain(&ran))
        }
    }

    /// rclone has no "only if it is not there": it looks first, so two devices creating the
    /// phrase at the same instant could both believe they made it.
    fn put_new(&self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        if self.has(name)? {
            return Ok(false);
        }
        self.put(name, bytes).map(|()| true)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let path = self.file(name)?;
        let ran = self.run(&["deletefile", &path], None, MAX_REMOTES_BYTES)?;
        // Deleting what is not there is an error for rclone, not for the sync.
        if ran.code == Some(0) || !self.has(name)? {
            Ok(())
        } else {
            Err(explain(&ran))
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn only_configured_remotes_are_accepted() {
        for (typed, kept) in [
            ("nube:", "nube:"),
            (" nube:Copias/brujula/ ", "nube:Copias/brujula"),
            ("Mi Drive:x", "Mi Drive:x"),
            ("s3_1:cubo/carpeta", "s3_1:cubo/carpeta"),
            ("disco:/", "disco:/"),
        ] {
            assert_eq!(parse_remote(typed).as_deref(), Ok(kept), "{typed}");
        }
        for bad in [
            "",
            "nube",
            ":local:/etc",
            "nube,ssh=sh -c id:x",
            ":sftp,ssh='touch /tmp/x':",
            "-remote:x",
            "a/b:x",
            "nube:../fuera",
            "nube:a/../b",
            "nu\nbe:x",
            &"a".repeat(600),
        ] {
            assert!(parse_remote(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_complaint_is_shown_without_its_date() {
        assert_eq!(
            undated("2026/12/21 20:48:29 Failed to cat: nothing"),
            "Failed to cat: nothing"
        );
        for kept in ["didn't find section in config file", "a b c", ""] {
            assert_eq!(undated(kept), kept);
        }
    }

    /// A stand-in for rclone: the remote `t:` is a folder, with rclone's exit codes.
    fn fake(name: &str) -> (PathBuf, String) {
        let dir =
            std::env::temp_dir().join(format!("brujula-rclone-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("remote")).unwrap();
        let program = dir.join("rclone");
        let script = format!(
            r#"#!/bin/sh
root='{root}'
for a in "$@"; do echo "$a" >> "$root.args"; done
cmd=$1
if [ "$cmd" = listremotes ]; then printf 't:\n:bad:\nother:\n'; exit 0; fi
if [ "$cmd" = lsjson ]; then path=$4; elif [ "$cmd" = cat ]; then path=$4; else path=$2; fi
path="$root/${{path#t:}}"
case "$cmd" in
mkdir) mkdir -p "$path" ;;
rcat) cat > "$path" ;;
cat) case "$path" in
  */bucket/*) [ -f "$path" ] || exit 0 ;;
  *) [ -f "$path" ] || {{ echo 'directory not found' >&2; exit 3; }} ;;
  esac
  head -c "$3" "$path" ;;
deletefile) [ -f "$path" ] || {{ echo "doesn't exist" >&2; exit 1; }}; rm "$path" ;;
lsjson)
  [ -d "$path" ] || {{ echo '['; echo 'directory not found' >&2; exit 3; }}
  printf '['
  sep=
  for f in "$path"/*; do
    [ -f "$f" ] || continue
    printf '%s{{"Path":"%s","Name":"%s","Size":%s,"ModTime":"2026-01-01T00:00:00Z","IsDir":false}}' \
      "$sep" "${{f##*/}}" "${{f##*/}}" "$(wc -c < "$f" | tr -d ' ')"
    sep=,
  done
  printf ']' ;;
*) echo "unknown $cmd" >&2; exit 1 ;;
esac
"#,
            root = dir.join("remote").display()
        );
        // A child writes it: were this process to hold it open for writing, a command another
        // test starts meanwhile would inherit that and running the script would fail ("Text
        // file busy").
        let mut writer = Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&program)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        assert!(writer.wait().unwrap().success());
        let program = program.to_str().unwrap().to_owned();
        (dir, program)
    }

    #[test]
    fn a_remote_stores_lists_reads_and_deletes() {
        let (dir, program) = fake("ops");
        let store = Rclone::new(&program, "t:").unwrap();
        assert_eq!(store.exists(), Ok(false));
        assert_eq!(store.list(), Ok(Vec::new()));
        store.ensure().unwrap();
        store.ensure().unwrap();
        assert_eq!(store.exists(), Ok(true));
        store.put("a.brjs", b"one").unwrap();
        store.put("a.brjs", b"two!").unwrap();
        assert_eq!(store.read("a.brjs", 100).unwrap().unwrap(), b"two!");
        assert_eq!(store.read("no.brjs", 100), Ok(None));
        assert!(store.read("a.brjs", 2).is_err(), "bigger than allowed");
        assert_eq!(store.put_new("k.json", b"1"), Ok(true));
        assert_eq!(store.put_new("k.json", b"2"), Ok(false));
        assert_eq!(store.read("k.json", 100).unwrap().unwrap(), b"1");
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|e| e.name == "a.brjs" && e.len == 4));
        store.delete("a.brjs").unwrap();
        store.delete("a.brjs").unwrap();
        assert_eq!(store.read("a.brjs", 100), Ok(None));
        assert!(store.put("../x", b"x").is_err());
        let args = std::fs::read_to_string(dir.join("remote.args")).unwrap();
        assert!(
            args.contains("--ask-password=false"),
            "never waits for a password"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_remote_syncs_through_the_same_code_as_a_folder() {
        let (dir, program) = fake("sync");
        let store = Rclone::new(&program, "t:copias").unwrap();
        assert_eq!(
            crate::sync::write_key_file_in(&store, "first", false).map(|_| ()),
            Ok(())
        );
        assert!(crate::sync::write_key_file_in(&store, "second", false).is_err());
        assert_eq!(
            crate::sync::read_key_file_in(&store).unwrap().as_deref(),
            Some("first")
        );
        assert!(dir.join("remote/copias/Brujula/keys.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_file_that_reads_as_empty_is_still_missing() {
        let (dir, program) = fake("bucket");
        let store = Rclone::new(&program, "t:bucket").unwrap();
        store.ensure().unwrap();
        assert_eq!(store.read("keys.json", 100), Ok(None));
        assert_eq!(crate::sync::read_key_file_in(&store), Ok(None));
        store.put("empty.brjs", b"").unwrap();
        assert_eq!(store.read("empty.brjs", 100), Ok(Some(Vec::new())));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remotes_are_listed_and_a_missing_rclone_is_said_in_words() {
        let (dir, program) = fake("remotes");
        assert_eq!(list_remotes(&program).unwrap(), ["t:", "other:"]);
        let why = list_remotes("/no/such/rclone").unwrap_err();
        assert!(why.contains("instalado"), "{why}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

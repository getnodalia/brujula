// SPDX-License-Identifier: GPL-3.0-or-later
//! The DRM player: an Electron build with Widevine (castLabs' "ECS" releases) that Brújula
//! downloads the first time a protected site is opened. It runs with no window: what it draws is
//! shown inside the tab, and what the tab gets goes to it (see [`crate::drm_embed`]).
//!
//! Why not the engine of Brújula: WebKitGTK cannot load Widevine (see [`crate::drm`]). Why not
//! CEF: it loads Widevine, but its public builds leave out H.264 and AAC, which Netflix,
//! Disney+ and Spotify use. This build has both; checked on a real PC with a probe page
//! (`requestMediaKeySystemAccess('com.widevine.alpha')`: H.264, AAC, VP9 and AV1 accepted;
//! E-AC3 and H.265 are not).
//!
//! Nothing of Google's or castLabs' is shipped inside Brújula: the zip comes from castLabs' own
//! release page, is checked against a hash written here, and goes in the user's data folder; the
//! Widevine module itself is fetched by the player on its first run. This module is the logic
//! with no interface: where it lives, how it is unpacked and checked, how it is started.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The castLabs release this version of Brújula knows. Raising it means testing the new one
/// first and changing the hash with it.
pub const VERSION: &str = "45.5.0+wvcus";
/// SHA-256 of the zip, from the release's `SHASUMS256.txt`.
pub const ZIP_SHA256: &str = "e935b347a661ad4f12714fae91bdc63d3be650bc2742d20485114f13a600914f";
pub const ZIP_URL: &str = "https://github.com/castlabs/electron-releases/releases/download/v45.5.0%2Bwvcus/electron-v45.5.0%2Bwvcus-linux-x64.zip";
/// Size of the zip, in bytes (about 124 MB); more than this is not that file.
pub const MAX_ZIP_BYTES: u64 = 200 * 1024 * 1024;

const MAIN_JS: &str = include_str!("drm_player/embed.js");
const PRELOAD_JS: &str = include_str!("drm_player/preload.js");
const PACKAGE_JSON: &str =
    "{\"name\":\"brujula-drm-player\",\"version\":\"1.0.0\",\"main\":\"main.js\"}\n";
const MAX_FILES: usize = 3000;
const MAX_FILE_BYTES: u64 = 400 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// What has to be executable after unpacking: the zip does not keep the permissions.
const EXECUTABLES: &[&str] = &["electron", "chrome_crashpad_handler", "chrome-sandbox"];

/// The folder of the player inside Brújula's data folder.
pub fn dir(data_root: &Path) -> PathBuf {
    data_root.join("drm-player")
}

fn binary(root: &Path) -> PathBuf {
    root.join("electron").join("electron")
}

fn marker(root: &Path) -> PathBuf {
    root.join("electron").join(".brujula-version")
}

/// Whether the player of this version is unpacked and complete.
pub fn installed(root: &Path) -> bool {
    std::fs::read_to_string(marker(root)).is_ok_and(|v| v.trim() == VERSION)
        && binary(root).is_file()
}

/// The place a download is written to, next to where it will be unpacked.
pub fn download_path(root: &Path) -> PathBuf {
    root.join("download.zip.part")
}

/// Whether the file at `path` is the zip this version expects.
pub fn verify_zip(path: &Path) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_ZIP_BYTES {
            return Err("el archivo es demasiado grande".to_owned());
        }
        hasher.update(&buf[..n]);
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest == ZIP_SHA256 {
        Ok(())
    } else {
        Err("la descarga no coincide con la versión esperada".to_owned())
    }
}

/// Unpacks the verified zip into `root/electron`, writes the launcher files and marks the
/// version. Anything half-done is removed first, so a failure leaves nothing that looks complete.
pub fn install(root: &Path, zip_path: &Path) -> Result<(), String> {
    verify_zip(zip_path)?;
    let target = root.join("electron");
    let staging = root.join("electron.new");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let result = extract(zip_path, &staging).and_then(|()| {
        if !staging.join("electron").is_file() {
            return Err("el archivo no trae el programa".to_owned());
        }
        std::fs::write(staging.join(".brujula-version"), VERSION).map_err(|e| e.to_string())
    });
    if let Err(why) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(why);
    }
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&staging, &target).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(zip_path);
    write_launcher(root, None)
}

/// Writes the page that runs inside the player. Done at every start: it belongs to this
/// version of Brújula, not to the download. `passkeys` is the function that gives a page its
/// WebAuthn objects, `None` when passkeys are turned off.
pub fn write_launcher(root: &Path, passkeys: Option<&str>) -> Result<(), String> {
    let app = root.join("app");
    std::fs::create_dir_all(&app).map_err(|e| e.to_string())?;
    std::fs::write(app.join("main.js"), MAIN_JS).map_err(|e| e.to_string())?;
    let preload = passkeys.map_or(String::new(), |p| {
        PRELOAD_JS.replacen("func: PAGE_SCRIPT", &format!("func: {p}"), 1)
    });
    std::fs::write(app.join("preload.js"), preload).map_err(|e| e.to_string())?;
    std::fs::write(app.join("package.json"), PACKAGE_JSON).map_err(|e| e.to_string())
}

fn extract(zip_path: &Path, dest: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| format!("zip no válido: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err("demasiados archivos".to_owned());
    }
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("zip: {e}"))?;
        let absolute = matches!(entry.name_raw().first(), Some(b'/' | b'\\'));
        let Some(rel) = entry.enclosed_name().filter(|_| !absolute) else {
            return Err("nombre peligroso en el zip".to_owned());
        };
        let target = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        // Links and special files are not needed: the player is plain files.
        if entry
            .unix_mode()
            .is_some_and(|m| m & 0o170_000 != 0o100_000 && m & 0o170_000 != 0)
        {
            continue;
        }
        if entry.size() > MAX_FILE_BYTES {
            return Err("archivo demasiado grande".to_owned());
        }
        total += entry.size();
        if total > MAX_TOTAL_BYTES {
            return Err("el contenido es demasiado grande".to_owned());
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut entry.by_ref().take(MAX_FILE_BYTES + 1), &mut out)
            .map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        if copied > MAX_FILE_BYTES {
            return Err("archivo demasiado grande".to_owned());
        }
        let name = rel.to_string_lossy();
        let mode = if EXECUTABLES.contains(&name.as_ref()) {
            0o755
        } else {
            0o644
        };
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The variable that tells the player the folder of its pictures.
pub const FRAMES_VAR: &str = "BRUJULA_DRM_FRAMES";

/// What to run to start the player: the program and its arguments, never a shell line. `profile` is the folder of its sessions.
pub fn command(root: &Path, profile: &Path) -> Result<(PathBuf, Vec<std::ffi::OsString>), String> {
    if !installed(root) {
        return Err("el reproductor no está instalado".to_owned());
    }
    let mut switch = std::ffi::OsString::from("--user-data-dir=");
    switch.push(profile);
    let main = root.join("app").join("main.js").into_os_string();
    Ok((binary(root), vec![switch, main]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("brujula-drm-player-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in files {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn a_zip_that_is_not_the_expected_one_is_refused() {
        let dir = scratch("hash");
        let zip = dir.join("x.zip");
        zip_with(&zip, &[("electron", b"x")]);
        assert!(install(&dir, &zip).is_err());
        assert!(!installed(&dir));
        assert!(!dir.join("electron").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unpacking_keeps_the_program_executable_and_refuses_paths_that_leave_the_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("extract");
        let zip = dir.join("ok.zip");
        zip_with(&zip, &[("electron", b"bin"), ("locales/es.pak", b"p")]);
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        extract(&zip, &out).unwrap();
        let mode = out
            .join("electron")
            .metadata()
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(
            out.join("locales/es.pak")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );

        let evil = dir.join("evil.zip");
        zip_with(&evil, &[("../escape", b"x")]);
        assert!(extract(&evil, &out).is_err());
        assert!(!dir.join("escape").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_command_needs_an_installed_player_of_this_version() {
        let dir = scratch("command");
        let own = Path::new("/p");
        assert!(command(&dir, own).is_err());
        std::fs::create_dir_all(dir.join("electron")).unwrap();
        std::fs::write(dir.join("electron/electron"), b"x").unwrap();
        std::fs::write(marker(&dir), VERSION).unwrap();
        assert!(installed(&dir));
        let (program, args) = command(&dir, own).unwrap();
        assert!(program.ends_with("electron/electron"));
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "--user-data-dir=/p");
        assert!(Path::new(&args[1]).ends_with("app/main.js"));
        std::fs::write(marker(&dir), "0.0.1").unwrap();
        assert!(!installed(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_launcher_page_is_written_from_the_one_in_the_source() {
        let dir = scratch("launcher");
        write_launcher(&dir, Some("(replace) => { page(); }")).unwrap();
        let preload = std::fs::read_to_string(dir.join("app/preload.js")).unwrap();
        assert!(preload.contains("func: (replace) => { page(); }, args: [true]"));
        let main = std::fs::read_to_string(dir.join("app/main.js")).unwrap();
        assert!(
            main.contains("persist:drm")
                && main.contains("offscreen")
                && main.contains(FRAMES_VAR)
                && main.contains("components.whenReady")
        );
        assert!(std::fs::read_to_string(dir.join("app/package.json"))
            .unwrap()
            .contains("main.js"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_pinned_release_is_consistent() {
        assert!(ZIP_URL.contains("45.5.0"));
        assert_eq!(ZIP_SHA256.len(), 64);
        assert!(ZIP_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}

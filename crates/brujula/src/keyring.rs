//! The assistant's API keys and the key of the password vault, kept in the system keyring (GNOME
//! Keyring, KWallet or any other Secret Service) through `secret-tool`. A key is never written to a file of Brújula, never
//! put in an address and never printed: it goes to the keyring through the standard input of
//! `secret-tool`, so it is not in the process list either, and is read back only for the moment
//! a request needs it.

use nodalia_gtk::gtk::gio;
use zeroize::Zeroizing;

/// Longest key accepted. Real ones are far shorter.
const MAX_KEY: usize = 512;

fn attributes(provider: &str) -> Vec<String> {
    vec![
        "service".to_owned(),
        "brujula".to_owned(),
        "kind".to_owned(),
        "ai-key".to_owned(),
        "provider".to_owned(),
        provider.to_owned(),
        "profile".to_owned(),
        crate::paths::profile().to_owned(),
    ]
}

/// What the vault key is filed under: this profile's, never the file's contents.
fn vault_attributes() -> Vec<String> {
    vec![
        "service".to_owned(),
        "brujula".to_owned(),
        "kind".to_owned(),
        "vault-key".to_owned(),
        "profile".to_owned(),
        crate::paths::profile().to_owned(),
    ]
}

/// What the key that seals the cloud files is filed under: this profile's.
fn sync_attributes() -> Vec<String> {
    vec![
        "service".to_owned(),
        "brujula".to_owned(),
        "kind".to_owned(),
        "sync-key".to_owned(),
        "profile".to_owned(),
        crate::paths::profile().to_owned(),
    ]
}

/// What the app password of the sync server is filed under: this profile's.
fn webdav_attributes() -> Vec<String> {
    vec![
        "service".to_owned(),
        "brujula".to_owned(),
        "kind".to_owned(),
        "webdav-pass".to_owned(),
        "profile".to_owned(),
        crate::paths::profile().to_owned(),
    ]
}

/// A key as the user pasted it: one word, printable.
pub fn clean_key(text: &str) -> Option<Zeroizing<String>> {
    let key = text.trim();
    (!key.is_empty() && key.len() <= MAX_KEY && key.chars().all(|c| c.is_ascii_graphic()))
        .then(|| Zeroizing::new(key.to_owned()))
}

/// Runs `secret-tool` with `args`, giving it `input` on its standard input. Returns whether it
/// succeeded and what it printed.
async fn run(args: Vec<String>, input: Option<&str>) -> Result<(bool, Zeroizing<String>), String> {
    let mut argv: Vec<&str> = vec!["secret-tool"];
    argv.extend(args.iter().map(String::as_str));
    let argv: Vec<&std::ffi::OsStr> = argv.into_iter().map(std::ffi::OsStr::new).collect();
    let flags = gio::SubprocessFlags::STDOUT_PIPE
        | gio::SubprocessFlags::STDERR_SILENCE
        | if input.is_some() {
            gio::SubprocessFlags::STDIN_PIPE
        } else {
            gio::SubprocessFlags::STDIN_INHERIT
        };
    let process = gio::Subprocess::newv(&argv, flags).map_err(|_| {
        "Falta la herramienta secret-tool (paquete libsecret) para usar el llavero del sistema"
            .to_owned()
    })?;
    let (out, _) = process
        .communicate_utf8_future(input.map(str::to_owned))
        .await
        .map_err(|_| "No se pudo hablar con el llavero".to_owned())?;
    Ok((
        process.is_successful(),
        Zeroizing::new(out.map(|s| s.to_string()).unwrap_or_default()),
    ))
}

/// `label` must be ASCII: without a UTF-8 locale `secret-tool` refuses anything else.
async fn store_with(attrs: Vec<String>, label: &str, key: &str) -> Result<(), String> {
    let mut args = vec!["store".to_owned(), format!("--label={label}")];
    args.extend(attrs);
    let (ok, _) = run(args, Some(key)).await?;
    if ok {
        Ok(())
    } else {
        Err("El llavero del sistema no guardó la clave (¿está desbloqueado?)".to_owned())
    }
}

async fn lookup_with(attrs: Vec<String>) -> Option<Zeroizing<String>> {
    let mut args = vec!["lookup".to_owned()];
    args.extend(attrs);
    let (ok, out) = run(args, None).await.ok()?;
    if !ok {
        return None;
    }
    let key = out.trim_end_matches(['\n', '\r']);
    clean_key(key)
}

async fn clear_with(attrs: Vec<String>) -> Result<(), String> {
    let mut args = vec!["clear".to_owned()];
    args.extend(attrs);
    run(args, None).await.map(|_| ())
}

/// Keeps `key` for `provider`, replacing the one there was.
pub async fn store(provider: &str, label: &str, key: &str) -> Result<(), String> {
    store_with(attributes(provider), label, key).await
}

/// The key of `provider`, if there is one.
pub async fn lookup(provider: &str) -> Option<Zeroizing<String>> {
    lookup_with(attributes(provider)).await
}

/// Forgets the key of `provider`.
pub async fn clear(provider: &str) -> Result<(), String> {
    clear_with(attributes(provider)).await
}

/// Keeps the key of the password vault of this profile, replacing the one there was.
pub async fn store_vault_key(key: &str) -> Result<(), String> {
    store_with(vault_attributes(), "Brujula: clave de las contrasenas", key).await
}

/// The key of the password vault of this profile, if the keyring has one.
pub async fn lookup_vault_key() -> Option<Zeroizing<String>> {
    lookup_with(vault_attributes()).await
}

/// Forgets the key of the password vault of this profile.
pub async fn clear_vault_key() -> Result<(), String> {
    clear_with(vault_attributes()).await
}

/// Keeps the key that seals the cloud files of this profile, replacing the one there was.
pub async fn store_sync_key(key: &str) -> Result<(), String> {
    store_with(
        sync_attributes(),
        "Brujula: clave de la sincronizacion",
        key,
    )
    .await
}

/// The key that seals the cloud files of this profile, if the keyring has one.
pub async fn lookup_sync_key() -> Option<Zeroizing<String>> {
    lookup_with(sync_attributes()).await
}

/// Forgets the key that seals the cloud files of this profile.
pub async fn clear_sync_key() -> Result<(), String> {
    clear_with(sync_attributes()).await
}

/// Keeps the app password of this profile's sync server, replacing the one there was.
pub async fn store_webdav_password(password: &str) -> Result<(), String> {
    store_with(
        webdav_attributes(),
        "Brujula: servidor de sincronizacion",
        password,
    )
    .await
}

/// The app password of the sync server, if the keyring has one.
pub async fn lookup_webdav_password() -> Option<Zeroizing<String>> {
    lookup_with(webdav_attributes()).await
}

/// Forgets the app password of the sync server.
pub async fn clear_webdav_password() -> Result<(), String> {
    clear_with(webdav_attributes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_one_printable_word() {
        assert_eq!(clean_key("  sk-abc_123 \n").unwrap().as_str(), "sk-abc_123");
        assert!(clean_key("").is_none());
        assert!(clean_key("   ").is_none());
        assert!(clean_key("two words").is_none());
        assert!(clean_key("clave\u{7}").is_none());
        assert!(clean_key("clavé").is_none());
        assert!(clean_key(&"k".repeat(MAX_KEY + 1)).is_none());
    }

    #[test]
    fn the_vault_key_is_filed_by_profile_and_is_not_an_ai_key() {
        let a = vault_attributes();
        assert_eq!(a.len() % 2, 0);
        assert!(a.contains(&"vault-key".to_owned()) && a.contains(&"profile".to_owned()));
        assert!(!a.contains(&"ai-key".to_owned()));
        // What the vault gives as its key is one printable word, as the keyring needs.
        let k = brujula_core::vault::Vault::create("correct horse").unwrap();
        assert!(clean_key(&k.export_key()).is_some());
    }

    #[test]
    fn the_sync_key_is_filed_apart_from_the_vault_key() {
        let a = sync_attributes();
        assert_eq!(a.len() % 2, 0);
        assert!(a.contains(&"sync-key".to_owned()) && a.contains(&"profile".to_owned()));
        assert!(!a.contains(&"vault-key".to_owned()) && !a.contains(&"ai-key".to_owned()));
        let k = brujula_core::synckey::DataKey::generate().unwrap();
        assert!(clean_key(&k.export()).is_some());
    }

    #[test]
    fn a_key_is_filed_by_provider_and_profile_never_by_its_value() {
        let a = attributes("openai");
        assert!(a.contains(&"openai".to_owned()));
        assert!(a.contains(&"profile".to_owned()));
        assert_eq!(a.len() % 2, 0);
    }
}

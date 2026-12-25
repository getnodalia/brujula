//! Protected video and music (DRM).
//!
//! Netflix, Disney+, Prime Video, Spotify and the like encrypt their streams and only hand the
//! key to a *content decryption module* (Widevine) that the browser loads through the Encrypted
//! Media Extensions (EME). WebKitGTK, the engine of Brújula, cannot do that: the builds that
//! distributions ship leave EME out (`ENABLE_ENCRYPTED_MEDIA` is only on for experimental
//! builds), and even with it on WebKitGTK has no Widevine loader (Thunder/OpenCDM, the only way
//! in, is a developer-only build option). `navigator.requestMediaKeySystemAccess` does not
//! exist in the page, whatever the settings say.
//!
//! So Brújula does the honest thing: it knows the sites that need DRM, says so instead of
//! showing a player that never starts, and hands the page to a browser on this computer that
//! does carry Widevine (Chrome, Edge, Firefox, Vivaldi, Brave, Opera…). This module is the logic
//! with no interface: which pages need it, which browsers can take them and how to start one.

/// Sites whose video or music is protected: the host (and its subdomains) and, when only part
/// of the site is protected, the path it has to start with.
const SITES: &[(&str, &str)] = &[
    ("netflix.com", ""),
    ("disneyplus.com", ""),
    ("hotstar.com", ""),
    ("max.com", ""),
    ("hbomax.com", ""),
    ("primevideo.com", ""),
    ("amazon.com", "/gp/video"),
    ("amazon.es", "/gp/video"),
    ("amazon.de", "/gp/video"),
    ("amazon.fr", "/gp/video"),
    ("amazon.it", "/gp/video"),
    ("amazon.co.uk", "/gp/video"),
    ("hulu.com", ""),
    ("paramountplus.com", ""),
    ("peacocktv.com", ""),
    ("tv.apple.com", ""),
    ("crunchyroll.com", ""),
    ("skyshowtime.com", ""),
    ("movistarplus.es", ""),
    ("filmin.es", ""),
    ("rakuten.tv", ""),
    ("dazn.com", ""),
    ("atresplayer.com", ""),
    ("mitele.es", ""),
    ("discoveryplus.com", ""),
    ("starz.com", ""),
    ("open.spotify.com", ""),
    ("listen.tidal.com", ""),
    ("music.amazon.com", ""),
    ("music.amazon.es", ""),
    ("music.apple.com", ""),
    ("deezer.com", ""),
    ("mubi.com", ""),
    ("viki.com", ""),
    ("hidive.com", ""),
    ("now.com", ""),
    ("nowtv.com", ""),
    ("nowtv.it", ""),
    ("sky.com", "/watch"),
    ("canalplus.com", ""),
    ("viaplay.com", ""),
    ("joyn.de", ""),
    ("channel4.com", ""),
    ("fubo.tv", ""),
    ("f1tv.formula1.com", ""),
    ("flooxer.com", ""),
];

/// Sites that play without DRM, whoever marked them: in the player they lose the session of the
/// tab, and Google refuses to sign in there. Their protected corners (`tv.youtube.com`) are not
/// covered.
const PLAIN_SITES: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "twitch.tv",
];

/// Whether a host is one of the sites that play without DRM.
pub fn plain_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    // The second one is a step of signing in to Google anywhere, not a page to look at.
    !matches!(host.as_str(), "tv.youtube.com" | "accounts.youtube.com")
        && PLAIN_SITES.iter().any(|s| {
            host.strip_suffix(s)
                .is_some_and(|r| r.is_empty() || r.ends_with('.'))
        })
}

/// Whether `url` is of a site that plays without DRM.
pub fn plays_plain(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(plain_host))
        .unwrap_or(false)
}

/// Whether `url` is the page where Google says that it will not sign in from this browser.
pub fn google_refused(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.host_str() == Some("accounts.google.com") && u.path().ends_with("/signin/rejected")
    })
}

/// What is said then: Google turns away every engine that lives inside another program.
pub const GOOGLE_REFUSED: &str = "Google no deja iniciar sesión dentro del reproductor de contenido protegido. No es un problema de tu cuenta: vuelve atrás y entra en esta web con tu correo y contraseña.";

/// How many sites the user may add on top of the built-in ones, and how long a name can be.
pub const MAX_EXTRA_SITES: usize = 200;

/// The protected site `url` belongs to, as the host to show and to remember (`netflix.com`), or
/// `None` when it is not one. `extra` holds the hosts the user marked themselves.
pub fn needs_drm(url: &str, extra: &[String]) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let path = parsed.path();
    for (site, prefix) in SITES {
        if (host == *site || host.ends_with(&format!(".{site}"))) && path.starts_with(prefix) {
            return Some((*site).to_owned());
        }
    }
    if plain_host(&host) {
        return None;
    }
    extra
        .iter()
        .find(|e| host == **e || host.ends_with(&format!(".{e}")))
        .cloned()
}

/// Takes the site of `url` out of the ones the person added (`extra`): the host it was known by,
/// and whether it was one of theirs. `None` when `url` is not protected.
pub fn forget(extra: &mut Vec<String>, url: &str) -> Option<(String, bool)> {
    let host = needs_drm(url, extra)?;
    let before = extra.len();
    extra.retain(|h| *h != host);
    let added = extra.len() != before;
    Some((host, added))
}

/// The engine behind a browser decides how its window is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Chrome and everything built on it: `--app=<url>` opens a bare window with only the site.
    Chromium,
    /// Firefox has no such mode: `--new-window <url>`.
    Firefox,
}

/// Where the Widevine of a browser comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Widevine {
    /// It ships with the browser.
    Included,
    /// The browser fetches it the first time a protected site asks (Firefox says so and asks).
    OnFirstUse,
    /// Open-source builds that distributions package leave it out.
    NotIncluded,
}

/// A browser that can play protected content, if it is installed.
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: &'static str,
    pub name: &'static str,
    /// Commands to look for in `PATH`, then Flatpak ids (their launchers are in `exports/bin`).
    pub programs: &'static [&'static str],
    pub family: Family,
    pub widevine: Widevine,
}

/// In the order they are offered: the ones that play out of the box first.
pub const CANDIDATES: &[Candidate] = &[
    Candidate {
        id: "chrome",
        name: "Google Chrome",
        programs: &["google-chrome-stable", "google-chrome", "com.google.Chrome"],
        family: Family::Chromium,
        widevine: Widevine::Included,
    },
    Candidate {
        id: "edge",
        name: "Microsoft Edge",
        programs: &[
            "microsoft-edge-stable",
            "microsoft-edge",
            "com.microsoft.Edge",
        ],
        family: Family::Chromium,
        widevine: Widevine::Included,
    },
    Candidate {
        id: "firefox",
        name: "Firefox",
        programs: &["firefox", "firefox-esr", "org.mozilla.firefox"],
        family: Family::Firefox,
        widevine: Widevine::OnFirstUse,
    },
    Candidate {
        id: "zen",
        name: "Zen",
        programs: &["zen-browser", "zen", "app.zen_browser.zen"],
        family: Family::Firefox,
        widevine: Widevine::OnFirstUse,
    },
    Candidate {
        id: "vivaldi",
        name: "Vivaldi",
        programs: &["vivaldi-stable", "vivaldi", "com.vivaldi.Vivaldi"],
        family: Family::Chromium,
        widevine: Widevine::OnFirstUse,
    },
    Candidate {
        id: "brave",
        name: "Brave",
        programs: &["brave", "brave-browser", "com.brave.Browser"],
        family: Family::Chromium,
        widevine: Widevine::OnFirstUse,
    },
    Candidate {
        id: "opera",
        name: "Opera",
        programs: &["opera", "com.opera.Opera"],
        family: Family::Chromium,
        widevine: Widevine::OnFirstUse,
    },
    Candidate {
        id: "chromium",
        name: "Chromium",
        programs: &["chromium", "chromium-browser", "org.chromium.Chromium"],
        family: Family::Chromium,
        widevine: Widevine::NotIncluded,
    },
];

/// A candidate that is installed, with the program that starts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: &'static str,
    pub name: &'static str,
    pub program: String,
    pub family: Family,
    pub widevine: Widevine,
}

/// The installed browsers, in offer order. `locate` answers with the full path of a program
/// when it exists; the caller decides where to look (`PATH`, the Flatpak exports).
pub fn installed(locate: impl Fn(&str) -> Option<String>) -> Vec<Found> {
    CANDIDATES
        .iter()
        .filter_map(|c| {
            let program = c.programs.iter().find_map(|p| locate(p))?;
            Some(Found {
                id: c.id,
                name: c.name,
                program,
                family: c.family,
                widevine: c.widevine,
            })
        })
        .collect()
}

/// The one to open a page with: the person's choice when it is installed, else the first one
/// that carries Widevine, else the first that can get it, else whatever is there.
pub fn choose<'a>(found: &'a [Found], preferred: &str) -> Option<&'a Found> {
    found
        .iter()
        .find(|f| !preferred.is_empty() && f.id == preferred)
        .or_else(|| found.iter().find(|f| f.widevine == Widevine::Included))
        .or_else(|| found.iter().find(|f| f.widevine == Widevine::OnFirstUse))
        .or_else(|| found.first())
}

/// The id `drm_browser` holds when the person picked Brújula's own player.
pub const PLAYER_ID: &str = "brujula";
pub const PLAYER_NAME: &str = "Reproductor de Brújula";

/// Whether the player (see [`crate::drm_player`]) exists for this computer: the build that
/// carries Widevine is only made for Linux on x86-64.
pub fn player_supported() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
}

/// Whether `id` names a browser in the table, or the player (what `drm_browser` may hold).
pub fn known_browser(id: &str) -> bool {
    id == PLAYER_ID || CANDIDATES.iter().any(|c| c.id == id)
}

/// Where a protected page goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route<'a> {
    /// Brújula's own player; it is downloaded first if it is not there yet.
    Player,
    /// Another browser on this computer.
    Browser(&'a Found),
    /// Nothing can play it.
    Nowhere,
}

/// The person's pick when it can be used, else the player where there is one (it keeps the film
/// inside Brújula's own windows and needs nothing installed), else the best browser found.
pub fn route<'a>(found: &'a [Found], preferred: &str, player_supported: bool) -> Route<'a> {
    if preferred == PLAYER_ID && player_supported {
        return Route::Player;
    }
    if let Some(f) = found
        .iter()
        .find(|f| !preferred.is_empty() && f.id == preferred)
    {
        return Route::Browser(f);
    }
    if player_supported {
        return Route::Player;
    }
    choose(found, preferred).map_or(Route::Nowhere, Route::Browser)
}

/// Whether two addresses are of the same host.
pub fn same_site(a: &str, b: &str) -> bool {
    let host = |u: &str| url::Url::parse(u).ok()?.host_str().map(str::to_owned);
    host(a).is_some_and(|h| host(b).as_ref() == Some(&h))
}

/// The sentence of the notice when the player could take the page and is not here yet.
pub fn player_notice(host: &str) -> String {
    format!(
        "{host} usa vídeo o música con protección (DRM). Brújula puede mostrarlo en esta misma pestaña con su reproductor, que se descarga una vez (unos 125 MB)."
    )
}

/// What is said the first time the player shows a site.
pub fn player_shown(host: &str) -> String {
    format!(
        "{host} se muestra con el reproductor de contenido protegido (DRM). Guarda sus propias sesiones: puede que tengas que entrar en tu cuenta una vez."
    )
}

/// A note for the preferences page when the player is what will be used.
pub fn player_summary(ready: bool) -> String {
    if ready {
        "Se ve en la misma pestaña con el Reproductor de Brújula, que ya está instalado.".to_owned()
    } else {
        "Se ve en la misma pestaña con el Reproductor de Brújula; se descarga la primera vez (unos 125 MB) y Widevine lo baja él mismo.".to_owned()
    }
}

/// What to run to open `url` in `found`: the program and its arguments, never a shell line.
/// Only plain web addresses go out of Brújula this way.
pub fn command(found: &Found, url: &str) -> Result<(String, Vec<String>), String> {
    let parsed = url::Url::parse(url).map_err(|_| "not an address".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("only web addresses".to_owned());
    }
    // The parsed form is escaped: no spaces, quotes or control characters get through.
    let url = parsed.as_str().to_owned();
    let args = match found.family {
        Family::Chromium => vec![format!("--app={url}")],
        Family::Firefox => vec!["--new-window".to_owned(), url],
    };
    Ok((found.program.clone(), args))
}

/// The sentence of the notice for the site `host`.
pub fn notice(host: &str, found: Option<&Found>) -> String {
    match found {
        Some(f) => format!(
            "{host} usa contenido con protección (DRM) y el motor de Brújula no puede reproducirlo. {} sí.",
            f.name
        ),
        None => format!(
            "{host} usa contenido con protección (DRM) y el motor de Brújula no puede reproducirlo. Instala Chrome o Firefox para verlo."
        ),
    }
}

/// A note for the preferences page: what is installed and what it will do.
pub fn summary(found: &[Found], preferred: &str) -> String {
    match choose(found, preferred) {
        None => "No hay ningún navegador con Widevine instalado (Chrome, Edge, Firefox, Vivaldi, Brave u Opera).".to_owned(),
        Some(f) => {
            let how = match f.widevine {
                Widevine::Included => "reproduce DRM sin pasos extra",
                Widevine::OnFirstUse => "descarga Widevine la primera vez que se lo pide una web",
                Widevine::NotIncluded => {
                    "normalmente no trae Widevine: puede que tampoco reproduzca DRM"
                }
            };
            format!("Se abriría en {}, que {how}.", f.name)
        }
    }
}

/// Adds `host` to `list` (kept short and sorted, no repeats); false if it was not a host or the
/// list is full.
pub fn remember(list: &mut Vec<String>, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let ok = !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if !ok {
        return false;
    }
    if list.contains(&host) {
        return true;
    }
    if list.len() >= MAX_EXTRA_SITES {
        return false;
    }
    list.push(host);
    list.sort();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(names: &'static [&'static str]) -> impl Fn(&str) -> Option<String> {
        move |p| names.contains(&p).then(|| format!("/usr/bin/{p}"))
    }

    #[test]
    fn known_sites_and_their_subdomains_need_drm() {
        for url in [
            "https://www.netflix.com/browse",
            "https://netflix.com/",
            "https://www.disneyplus.com/es-es/",
            "https://open.spotify.com/track/1",
            "https://play.max.com/x",
            "http://tv.apple.com/",
        ] {
            assert!(needs_drm(url, &[]).is_some(), "{url}");
        }
        assert_eq!(
            needs_drm("https://www.netflix.com/browse", &[]).as_deref(),
            Some("netflix.com")
        );
    }

    #[test]
    fn lookalikes_and_ordinary_sites_do_not() {
        for url in [
            "https://example.com/",
            "https://notnetflix.com/",
            "https://netflix.com.evil.example/",
            "https://youtube.com/watch?v=1",
            "https://spotify.com/",
            "about:blank",
            "brujula://settings",
            "javascript:alert(1)",
            "not a url",
        ] {
            assert!(needs_drm(url, &[]).is_none(), "{url}");
        }
    }

    #[test]
    fn only_the_video_part_of_amazon_is_protected() {
        assert!(needs_drm("https://www.amazon.es/gp/video/detail/X", &[]).is_some());
        assert!(needs_drm("https://www.amazon.es/dp/B000", &[]).is_none());
        assert!(needs_drm("https://www.primevideo.com/", &[]).is_some());
    }

    #[test]
    fn sites_the_user_added_count_and_match_subdomains() {
        let extra = vec!["mi-tele.example".to_owned()];
        assert_eq!(
            needs_drm("https://www.mi-tele.example/x", &extra).as_deref(),
            Some("mi-tele.example")
        );
        assert_eq!(
            needs_drm("https://play.mi-tele.example/x", &extra).as_deref(),
            Some("mi-tele.example")
        );
        assert!(needs_drm("https://otra.example/", &extra).is_none());
    }

    #[test]
    fn a_site_without_drm_is_never_a_protected_one() {
        let extra = vec!["youtube.com".to_owned()];
        for url in [
            "https://www.youtube.com/watch?v=1",
            "https://music.youtube.com/",
            "https://youtu.be/1",
        ] {
            assert!(needs_drm(url, &extra).is_none(), "{url}");
            assert!(plays_plain(url), "{url}");
        }
        assert!(needs_drm("https://tv.youtube.com/", &["tv.youtube.com".to_owned()]).is_some());
        for url in [
            "https://notyoutube.com/",
            "https://youtube.com.evil.example/",
            "https://accounts.google.com/",
            "https://accounts.youtube.com/accounts/SetSID",
            "https://tv.apple.com/",
            "about:blank",
        ] {
            assert!(!plays_plain(url), "{url}");
        }
    }

    #[test]
    fn the_refusal_of_google_is_known_by_its_address() {
        assert!(google_refused(
            "https://accounts.google.com/v3/signin/rejected?hl=es&rrk=46"
        ));
        for url in [
            "https://accounts.google.com/v3/signin/identifier?x=/signin/rejected",
            "https://accounts.google.com.evil.example/signin/rejected",
            "https://example.com/signin/rejected",
            "",
        ] {
            assert!(!google_refused(url), "{url}");
        }
    }

    #[test]
    fn installed_browsers_keep_the_offer_order_and_use_the_first_program_found() {
        let found = installed(here(&["firefox", "google-chrome", "google-chrome-stable"]));
        let ids: Vec<_> = found.iter().map(|f| f.id).collect();
        assert_eq!(ids, ["chrome", "firefox"]);
        assert_eq!(found[0].program, "/usr/bin/google-chrome-stable");
        assert!(installed(here(&[])).is_empty());
    }

    #[test]
    fn zen_is_offered_and_opens_like_firefox() {
        let found = installed(here(&["zen-browser"]));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id, found[0].family), ("zen", Family::Firefox));
        assert!(known_browser("zen"));
    }

    #[test]
    fn flatpak_launchers_are_found_too() {
        let found = installed(here(&["org.mozilla.firefox"]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "firefox");
    }

    #[test]
    fn the_choice_prefers_the_persons_pick_then_widevine_that_ships() {
        let found = installed(here(&["firefox", "chromium", "google-chrome"]));
        assert_eq!(choose(&found, "").map(|f| f.id), Some("chrome"));
        assert_eq!(choose(&found, "firefox").map(|f| f.id), Some("firefox"));
        // A pick that is not installed is ignored.
        assert_eq!(choose(&found, "brave").map(|f| f.id), Some("chrome"));
        let no_chrome = installed(here(&["chromium", "firefox"]));
        assert_eq!(choose(&no_chrome, "").map(|f| f.id), Some("firefox"));
        let only_chromium = installed(here(&["chromium"]));
        assert_eq!(choose(&only_chromium, "").map(|f| f.id), Some("chromium"));
        assert!(choose(&[], "").is_none());
    }

    #[test]
    fn the_command_is_built_per_family_and_never_through_a_shell() {
        let found = installed(here(&["firefox", "google-chrome-stable"]));
        let (program, args) = command(&found[0], "https://www.netflix.com/title/1?a=b").unwrap();
        assert_eq!(program, "/usr/bin/google-chrome-stable");
        assert_eq!(args, ["--app=https://www.netflix.com/title/1?a=b"]);
        let (_, args) = command(&found[1], "https://www.netflix.com/").unwrap();
        assert_eq!(args, ["--new-window", "https://www.netflix.com/"]);
    }

    #[test]
    fn the_command_refuses_what_is_not_a_web_address() {
        let found = installed(here(&["firefox"]));
        for url in [
            "--remote-debugging-port=1",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "brujula://settings",
            "",
        ] {
            assert!(command(&found[0], url).is_err(), "{url}");
        }
        // Spaces and quotes come out escaped, in one argument.
        let (_, args) = command(&found[0], "https://a.example/x y\"z").unwrap();
        assert_eq!(args.len(), 2);
        assert!(!args[1].contains(' ') && !args[1].contains('"'));
    }

    #[test]
    fn the_notice_names_the_browser_or_says_what_is_missing() {
        let found = installed(here(&["firefox"]));
        assert!(notice("netflix.com", found.first()).contains("Firefox"));
        assert!(notice("netflix.com", None).contains("Instala"));
        assert!(summary(&found, "").contains("Firefox"));
        assert!(summary(&[], "").contains("No hay"));
    }

    #[test]
    fn remembering_a_site_validates_dedups_and_caps() {
        let mut list = Vec::new();
        assert!(remember(&mut list, "Mi-Tele.Example"));
        assert!(remember(&mut list, "mi-tele.example"));
        assert_eq!(list, ["mi-tele.example"]);
        for bad in ["", "localhost", "a b.example", "x/y.example", "a;b.example"] {
            assert!(!remember(&mut list, bad), "{bad}");
        }
        for i in 0..MAX_EXTRA_SITES {
            remember(&mut list, &format!("s{i}.example"));
        }
        assert_eq!(list.len(), MAX_EXTRA_SITES);
        assert!(!remember(&mut list, "mas.example"));
        assert!(known_browser("firefox") && !known_browser("netscape"));
        assert!(known_browser(PLAYER_ID));
    }

    #[test]
    fn the_route_prefers_the_pick_then_the_player_then_a_browser() {
        let found = installed(here(&["firefox", "google-chrome"]));
        assert_eq!(route(&found, "", true), Route::Player);
        assert_eq!(route(&found, PLAYER_ID, true), Route::Player);
        assert!(matches!(route(&found, "firefox", true), Route::Browser(f) if f.id == "firefox"));
        // Not installed any more: back to the default.
        assert_eq!(route(&found, "vivaldi", true), Route::Player);
        // Where the player does not exist, the browsers do the work.
        assert!(matches!(route(&found, PLAYER_ID, false), Route::Browser(f) if f.id == "chrome"));
        assert!(matches!(route(&found, "", false), Route::Browser(f) if f.id == "chrome"));
        assert_eq!(route(&[], "", false), Route::Nowhere);
        assert_eq!(route(&[], "", true), Route::Player);
    }

    #[test]
    fn a_site_that_rewrites_its_address_is_still_the_same_one() {
        assert!(same_site(
            "https://tv.apple.com/",
            "https://tv.apple.com/es?ctx=1"
        ));
        assert!(!same_site(
            "https://tv.apple.com/",
            "https://www.apple.com/"
        ));
        assert!(!same_site("about:blank", "about:blank"));
    }

    #[test]
    fn the_player_notice_says_when_it_has_to_be_downloaded() {
        assert!(player_notice("netflix.com").contains("125 MB"));
        assert!(player_summary(false).contains("125 MB"));
        assert!(player_summary(true).contains("instalado"));
    }

    #[test]
    fn leaving_the_player_forgets_only_a_site_of_the_persons_own() {
        let mut sites = vec!["example.org".to_owned(), "cine.example".to_owned()];
        assert_eq!(
            forget(&mut sites, "https://www.netflix.com/title/1"),
            Some(("netflix.com".to_owned(), false))
        );
        assert_eq!(sites.len(), 2);
        assert_eq!(
            forget(&mut sites, "https://ver.cine.example/peli"),
            Some(("cine.example".to_owned(), true))
        );
        assert_eq!(sites, ["example.org"]);
        assert_eq!(forget(&mut sites, "https://otra.example/"), None);
    }
}

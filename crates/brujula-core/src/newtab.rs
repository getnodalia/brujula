//! The page a new tab shows behind the Spotlight: a greeting and nothing to click. Searching and
//! the bookmarks are in the Spotlight, which opens over it. The page also holds the search-engine
//! picker of the first run, which is a plain list of `brujula://` addresses that the browser
//! intercepts; none of it reaches the net, and it runs no scripts.

use crate::search::{self, Engine, ENGINES};
use base64::Engine as _;

pub const NEWTAB_URI: &str = "brujula://newtab";
pub const SET_ENGINE_PREFIX: &str = "brujula://set-engine/";
pub const CHOOSE_ENGINE_URI: &str = "brujula://choose-engine";

pub struct Strings {
    pub title: &'static str,
    pub choose_title: &'static str,
    pub choose_hint: &'static str,
    pub search_hint: &'static str,
    pub private_title: &'static str,
    pub private_hint: &'static str,
}

pub fn strings(lang: &str) -> Strings {
    if lang.to_lowercase().starts_with("es") {
        Strings {
            title: "Nueva pestaña",
            choose_title: "Elige tu buscador",
            choose_hint: "Puedes cambiarlo cuando quieras en los ajustes.",
            search_hint: "Busca o escribe una dirección",
            private_title: "Ventana privada",
            private_hint: "Al cerrarla no quedan historial, cookies ni pestañas. Las webs, tu proveedor de internet y quien lleve la red sí pueden ver lo que visitas.",
        }
    } else {
        Strings {
            title: "New tab",
            choose_title: "Choose your search engine",
            choose_hint: "You can change it any time in the settings.",
            search_hint: "Search or type an address",
            private_title: "Private window",
            private_hint: "Closing it leaves no history, cookies or tabs. The sites, your internet provider and whoever runs the network can still see what you visit.",
        }
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// What the page needs to draw itself.
pub struct Page<'a> {
    /// Shows the engine picker (first run, or the user asked) instead of the hint.
    pub choosing: bool,
    pub lang: &'a str,
    /// `system`, `light` or `dark`: the user's choice in the preferences.
    pub theme: &'a str,
    pub accent: &'a str,
    /// Hour of the day, 0 to 23, for the greeting.
    pub hour: u32,
    /// A private window: says what it does and does not hide.
    pub private: bool,
    /// The sites opened most, as tiles under the search.
    pub sites: &'a [Site],
}

/// A site of the page.
pub struct Site {
    pub url: String,
    pub name: String,
    /// Its icon, a PNG.
    pub icon: Option<Vec<u8>>,
}

fn tiles(sites: &[Site]) -> String {
    if sites.is_empty() {
        return String::new();
    }
    let tiles: String = sites
        .iter()
        .filter(|s| s.url.starts_with("https://") || s.url.starts_with("http://"))
        .map(|s| {
            let face = match &s.icon {
                Some(png) => format!(
                    r#"<img alt="" src="data:image/png;base64,{}">"#,
                    base64::engine::general_purpose::STANDARD.encode(png)
                ),
                None => {
                    let first: String = s
                        .name
                        .chars()
                        .take(1)
                        .flat_map(char::to_uppercase)
                        .collect();
                    format!("<i>{}</i>", escape(&first))
                }
            };
            format!(
                r#"<a class="site" href="{}"><span>{face}</span><b>{}</b></a>"#,
                escape(&s.url),
                escape(&s.name)
            )
        })
        .collect();
    format!(r#"<nav class="sites">{tiles}</nav>"#)
}

fn greeting(hour: u32, spanish: bool) -> &'static str {
    match (hour, spanish) {
        (5..=11, true) => "Buenos días",
        (12..=19, true) => "Buenas tardes",
        (_, true) => "Buenas noches",
        (5..=11, false) => "Good morning",
        (12..=17, false) => "Good afternoon",
        (18..=21, false) => "Good evening",
        (_, false) => "Good night",
    }
}

/// The page asking for the Spotlight.
pub const SEARCH_URI: &str = "brujula://search";

pub fn render(page: &Page) -> String {
    let s = strings(page.lang);
    let spanish = page.lang.to_lowercase().starts_with("es");
    let body = if page.choosing {
        picker(&s)
    } else {
        format!(
            r#"<a class="ask" href="{SEARCH_URI}"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/></svg><span>{}</span><kbd>Ctrl L</kbd></a>{}"#,
            escape(s.search_hint),
            if page.private {
                format!(r#"<p class="hint">{}</p>"#, escape(s.private_hint))
            } else {
                tiles(page.sites)
            }
        )
    };
    let theme = match page.theme {
        "light" | "dark" => page.theme,
        _ => "system",
    };
    let accent = crate::settings::parse_hex_color(page.accent)
        .unwrap_or_else(|| crate::settings::ACCENT_DEFAULT.to_owned());
    format!(
        r#"<!doctype html>
<html lang="{lang}" data-theme="{theme}"><head><meta charset="utf-8">{csp}
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>{faces}{palette}{css}</style></head>
<body style="--accent:{accent}"><main>
<header>{mascot}
<h1>{greeting}</h1></header>
{body}
</main></body></html>
"#,
        csp = crate::csp::meta(None),
        mascot = MASCOT,
        lang = escape(if page.lang.is_empty() {
            "en"
        } else {
            page.lang
        }),
        title = escape(s.title),
        faces = crate::fonts::FACES,
        palette = crate::palette::page_css(),
        css = CSS,
        greeting = if page.private {
            s.private_title
        } else {
            greeting(page.hour, spanish)
        },
    )
}

fn picker(s: &Strings) -> String {
    let buttons: String = ENGINES
        .iter()
        .map(|e| {
            format!(
                r#"<a class="engine" href="{SET_ENGINE_PREFIX}{}">{}<b>{}</b></a>"#,
                escape(e.id),
                e.badge(),
                escape(e.name)
            )
        })
        .collect();
    format!(
        r#"<section class="choose"><h2>{}</h2><p class="hint">{}</p><nav class="engines">{buttons}</nav></section>"#,
        escape(s.choose_title),
        escape(s.choose_hint),
    )
}

/// The engine id in a `brujula://set-engine/<id>` address, if it is a known engine.
pub fn parse_set_engine(uri: &str) -> Option<&'static Engine> {
    search::by_id(uri.strip_prefix(SET_ENGINE_PREFIX)?.trim_end_matches('/'))
}

/// The browser's mascot, Elcano, the navigator of the app icon, in a compass dial (see `mascot.svg`).
pub(crate) const MASCOT: &str = include_str!("mascot.svg");

const CSS: &str = r#"
*{box-sizing:border-box}
html,body{min-height:100%;margin:0}
body{background:var(--bg);color:var(--fg);-webkit-font-smoothing:antialiased}
main{width:min(44rem,calc(100% - 3rem));margin:0 auto;min-height:100vh;display:flex;flex-direction:column;justify-content:center;padding:3rem 0 12vh}
header{display:flex;flex-direction:column;align-items:center;gap:1.1rem;margin-bottom:2rem;text-align:center}
.mascot{width:6.5rem;height:6.5rem;overflow:visible}
.mascot .bob{animation:bob 5s ease-in-out 3;transform-origin:60px 120px}
@keyframes bob{0%,100%{transform:translateY(0)}50%{transform:translateY(-2px)}}
@media (prefers-reduced-motion:reduce){.mascot .bob{animation:none}}
h1{font-size:clamp(2rem,5vw,2.9rem);font-weight:600;letter-spacing:-.035em;line-height:1.05;margin:0;color:var(--fg);text-wrap:balance}
.ask{display:flex;align-items:center;gap:.8rem;height:3.5rem;padding:0 1rem 0 1.25rem;border-radius:1.1rem;background:var(--card);border:1px solid var(--line);box-shadow:var(--shadow);color:var(--muted);text-decoration:none;font-size:1.02rem}
.ask span{flex:1}
.ask:hover,.ask:focus-visible{border-color:var(--accent);color:var(--fg);outline:none}
kbd{font:inherit;font-size:.78rem;font-weight:550;color:var(--muted);background:var(--chip);border-radius:.5rem;padding:.28rem .55rem}
.sites{display:flex;flex-wrap:wrap;justify-content:center;gap:.2rem;margin-top:1.6rem}
.site{width:7rem;display:flex;flex-direction:column;align-items:center;gap:.55rem;padding:.8rem .4rem .7rem;border-radius:1rem;color:var(--fg);text-decoration:none}
.site:hover,.site:focus-visible{background:var(--chip);outline:none}
.site span{display:grid;place-items:center;width:3rem;height:3rem;border-radius:.95rem;background:var(--card);border:1px solid var(--line)}
.site img{width:1.5rem;height:1.5rem;object-fit:contain}
.site i{font-style:normal;font-weight:650;font-size:1.15rem;color:var(--accent)}
.site b{font-weight:500;font-size:.82rem;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
h2{font-size:.75rem;font-weight:600;letter-spacing:.09em;text-transform:uppercase;color:var(--muted);margin:0 0 .8rem;text-align:center}
.eng svg{width:64%;height:64%;display:block}
.eng{display:grid;place-items:center;flex:none;width:1.9rem;height:1.9rem;border-radius:.6rem;color:#fff;font-weight:750;font-size:1rem}
.choose{text-align:center;margin-top:0}
.choose h2{font-size:1.25rem;letter-spacing:0;text-transform:none;color:var(--fg);font-weight:600;margin:0 0 .4rem}
.hint{color:var(--muted);margin:0 0 1.6rem}
.ask+.hint{margin:1.6rem auto 0;max-width:30rem;text-align:center;line-height:1.55}
.engines{display:flex;flex-wrap:wrap;gap:.7rem;justify-content:center}
.engine{display:flex;align-items:center;gap:.7rem;padding:.65rem 1.1rem .65rem .7rem;border-radius:1rem;background:var(--card);border:1px solid var(--line);color:var(--fg);text-decoration:none;font-weight:500;box-shadow:var(--shadow)}
.engine:hover,.engine:focus-visible{border-color:var(--accent);outline:none}
@media (prefers-reduced-motion:no-preference){.engine{transition:border-color .15s,background .15s,box-shadow .15s}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn page(choosing: bool, lang: &str) -> Page<'_> {
        Page {
            choosing,
            lang,
            theme: "system",
            accent: "#0c9a58",
            hour: 10,
            private: false,
            sites: &[],
        }
    }

    #[test]
    fn the_page_has_no_search_box_and_runs_no_scripts() {
        let html = render(&page(false, "es"));
        assert!(!html.contains("<form") && !html.contains("<input"));
        assert!(!html.contains("<script"));
        assert!(html.contains("Ctrl L"));
    }

    #[test]
    fn the_sites_are_links_with_an_icon_or_a_letter() {
        let sites = [
            Site {
                url: "https://a.test/".into(),
                name: "a.test".into(),
                icon: Some(vec![1, 2, 3]),
            },
            Site {
                url: "https://b.test/".into(),
                name: "<b>".into(),
                icon: None,
            },
            Site {
                url: "javascript:alert(1)".into(),
                name: "x".into(),
                icon: None,
            },
        ];
        let mut p = page(false, "es");
        p.sites = &sites;
        let html = render(&p);
        assert!(html.contains("data:image/png;base64,AQID"));
        assert!(html.contains("&lt;b&gt;") && !html.contains("javascript:alert"));
        assert!(html.contains(SEARCH_URI));
    }

    #[test]
    fn picker_lists_every_engine_with_its_badge() {
        let html = render(&page(true, "en"));
        for e in ENGINES {
            assert!(
                html.contains(&format!("{SET_ENGINE_PREFIX}{}", e.id)),
                "{}",
                e.id
            );
            assert!(html.contains(&e.badge()), "{}", e.id);
        }
        assert!(html.contains("Choose your search engine"));
        assert!(!html.contains("Ctrl L"));
    }

    #[test]
    fn a_private_window_says_what_it_hides_and_shows_no_sites() {
        let sites = [Site {
            url: "https://a.test/".into(),
            name: "a.test".into(),
            icon: None,
        }];
        let mut p = page(false, "es");
        p.private = true;
        p.sites = &sites;
        let html = render(&p);
        assert!(html.contains("Ventana privada") && !html.contains("a.test"));
    }

    #[test]
    fn the_greeting_follows_the_hour_and_the_language() {
        let mut p = page(false, "es");
        assert!(render(&p).contains("Buenos días"));
        p.hour = 15;
        assert!(render(&p).contains("Buenas tardes"));
        p.hour = 2;
        p.lang = "en";
        assert!(render(&p).contains("Good night"));
    }

    #[test]
    fn the_theme_and_accent_come_from_the_settings_and_are_checked() {
        let mut p = page(false, "es");
        p.theme = "dark";
        p.accent = "#2563eb";
        let html = render(&p);
        assert!(html.contains(r#"data-theme="dark""#) && html.contains("--accent:#2563eb"));
        p.theme = "x\"><script>";
        p.accent = "red;background:url(x)";
        let html = render(&p);
        assert!(html.contains(r#"data-theme="system""#));
        assert!(html.contains("--accent:#0c9a58") && !html.contains("url(x)"));
    }

    #[test]
    fn engine_addresses_are_parsed_strictly() {
        assert_eq!(
            parse_set_engine("brujula://set-engine/duckduckgo")
                .unwrap()
                .id,
            "duckduckgo"
        );
        assert!(parse_set_engine("brujula://set-engine/evil").is_none());
        assert!(parse_set_engine("https://set-engine/google").is_none());
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(
            escape(r#"<a href="x">&'"#),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
        // A lang attribute from the environment must not break out of the attribute.
        let html = render(&page(false, r#"es"><script>x</script>"#));
        assert!(!html.contains("<script>x"));
    }
}

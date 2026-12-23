// SPDX-License-Identifier: GPL-3.0-or-later
//! The page shown in place of a site that did not load: what happened, in words, and what can be
//! done about it. The engine's own is a line of English on white.

use crate::icons::web_svg;
use crate::newtab::escape;

/// Why a page did not load, as far as the person is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// This computer has no network.
    Offline,
    /// No site has that name.
    NoSuchSite,
    /// The site did not answer, or closed the door.
    NoAnswer,
    /// It took too long.
    Slow,
    /// The certificate has expired, or is not valid yet.
    CertificateDate,
    /// The certificate belongs to another site.
    CertificateName,
    /// The certificate cannot be trusted for any other reason.
    Certificate,
    /// The process that drew the page ended.
    Crashed,
    Other,
}

impl Why {
    /// Icon, title and explanation; `{host}` stands for the site.
    fn words(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Offline => (
                "cloud",
                "Sin conexión a internet",
                "Este equipo no está conectado a ninguna red. Comprueba el wifi o el cable: la página se volverá a cargar sola cuando haya conexión.",
            ),
            Self::NoSuchSite => (
                "search",
                "No se encuentra este sitio",
                "No hay ningún sitio en {host}. Comprueba que la dirección esté bien escrita.",
            ),
            Self::NoAnswer => (
                "globe",
                "El sitio no responde",
                "{host} no ha aceptado la conexión. Puede estar caído o en mantenimiento. Prueba otra vez dentro de un rato.",
            ),
            Self::Slow => (
                "clock",
                "El sitio tarda demasiado",
                "{host} no ha respondido a tiempo. Puede tener mucha gente, o tu conexión ir lenta.",
            ),
            Self::CertificateDate => (
                "lock",
                "La conexión no es segura",
                "El certificado de {host} está caducado o todavía no vale. Comprueba la fecha y la hora de este equipo. Si están bien, el problema es del sitio.",
            ),
            Self::CertificateName => (
                "lock",
                "La conexión no es segura",
                "El certificado que presenta {host} es de otro sitio. Alguien podría estar haciéndose pasar por él, así que Brújula no lo ha abierto.",
            ),
            Self::Certificate => (
                "lock",
                "La conexión no es segura",
                "Brújula no puede comprobar que {host} sea quien dice ser, así que no lo ha abierto. No escribas contraseñas ni tarjetas en él desde esta red.",
            ),
            Self::Crashed => (
                "flash",
                "La página se ha cerrado",
                "Algo de {host} ha hecho fallar esta pestaña. Las demás siguen como estaban.",
            ),
            Self::Other => (
                "globe",
                "No se pudo abrir la página",
                "{host} no se ha podido cargar.",
            ),
        }
    }
}

/// The page for `url`. `detail` is what the engine said, for whoever has to look into it.
pub fn render(why: Why, url: &str, detail: &str, theme: &str, accent: &str) -> String {
    let theme = match theme {
        "light" | "dark" => theme,
        _ => "system",
    };
    let accent = crate::settings::parse_hex_color(accent)
        .unwrap_or_else(|| crate::settings::ACCENT_DEFAULT.to_owned());
    let host = crate::https::host_of(url).unwrap_or_else(|| "La página".to_owned());
    let (icon, title, text) = why.words();
    let web = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
    let again = if web {
        format!(r#"<a class="go" href="{}">Reintentar</a>"#, escape(url))
    } else {
        String::new()
    };
    let detail: String = detail.trim().chars().take(300).collect();
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(
            "<details><summary>Detalles</summary><p>{}</p><p>{}</p></details>",
            escape(&url.chars().take(500).collect::<String>()),
            escape(&detail)
        )
    };
    format!(
        r#"<!doctype html>
<html lang="es" data-theme="{theme}"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; font-src brujula-font:; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><style>{faces}{palette}{CSS}</style></head>
<body style="--accent:{accent}"><main>
<span class="mark">{icon}</span><h1>{title}</h1><p class="say">{text}</p>
{again}{detail}
</main></body></html>
"#,
        icon = web_svg(icon, 26),
        text = text.replace("{host}", &format!("<b>{}</b>", escape(&host))),
        faces = crate::fonts::FACES,
        palette = crate::palette::page_css(),
    )
}

const CSS: &str = "*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--fg);font-size:1rem;line-height:1.55;-webkit-font-smoothing:antialiased}\
main{width:min(30rem,calc(100% - 3rem));padding:3rem 0 5rem}\
.mark{display:inline-flex;padding:.8rem;border-radius:14px;background:var(--chip);color:var(--muted)}\
h1{margin:1.3rem 0 .5rem;font-size:1.75rem;font-weight:650;letter-spacing:-.025em;line-height:1.15;text-wrap:balance}\
.say{margin:0 0 1.6rem;color:var(--muted);text-wrap:pretty;overflow-wrap:anywhere}.say b{color:var(--fg);font-weight:600}\
.go{display:inline-block;padding:.6rem 1.15rem;border-radius:10px;background:var(--fg);color:var(--bg);font-weight:600;text-decoration:none}\
.go:hover{opacity:.88}:focus-visible{outline:2px solid var(--accent);outline-offset:3px;border-radius:10px}\
details{margin-top:2rem;font-size:.875rem;color:var(--muted)}summary{cursor:pointer;width:max-content}\
details p{margin:.5rem 0 0;overflow-wrap:anywhere;user-select:text}";

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Why; 9] = [
        Why::Offline,
        Why::NoSuchSite,
        Why::NoAnswer,
        Why::Slow,
        Why::CertificateDate,
        Why::CertificateName,
        Why::Certificate,
        Why::Crashed,
        Why::Other,
    ];

    #[test]
    fn every_reason_says_what_happened_and_offers_another_try() {
        for why in ALL {
            let page = render(why, "https://ejemplo.org/a?b=1&c=2", "x", "dark", "#0c9a58");
            assert!(page.contains(why.words().1), "{why:?}");
            assert!(!page.contains("{host}"));
            assert!(page.contains(r#"href="https://ejemplo.org/a?b=1&amp;c=2""#));
            assert!(page.contains(r#"data-theme="dark""#));
        }
    }

    #[test]
    fn nothing_of_the_address_or_the_error_is_markup() {
        let page = render(
            Why::Other,
            "https://ejemplo.org/\"><script>x</script>",
            "<img src=x onerror=y>",
            "x",
            "red;}",
        );
        assert!(!page.contains("<script>") && !page.contains("<img"));
        assert!(page.contains(r#"data-theme="system""#) && !page.contains("red;}"));
    }

    #[test]
    fn only_a_web_address_can_be_tried_again() {
        for url in ["javascript:alert(1)", "file:///etc/passwd", ""] {
            assert!(
                !render(Why::Other, url, "", "light", "").contains("href="),
                "{url}"
            );
        }
    }
}

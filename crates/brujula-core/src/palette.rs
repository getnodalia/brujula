// SPDX-License-Identifier: GPL-3.0-or-later
//! The neutral colours of Brújula, once for the window (Nodalia Design tokens, in GTK's CSS) and
//! once for the browser's own pages, so that both read as one surface. The accent is not here: it
//! is the person's choice (`settings::Appearance::accent`).

/// One set of neutrals, `#rrggbb` each.
pub struct Neutrals {
    /// Around the page.
    pub window: &'static str,
    /// The sidebar and the page's own cards.
    pub panel: &'static str,
    /// Menus, dialogs and the current tab.
    pub raised: &'static str,
    /// Fields and wells.
    pub sunken: &'static str,
    /// A control under the pointer, and pressed.
    pub hover: &'static str,
    pub pressed: &'static str,
    pub line: &'static str,
    pub edge: &'static str,
    pub ink: &'static str,
    pub ink2: &'static str,
    pub ink3: &'static str,
}

const LIGHT: Neutrals = Neutrals {
    window: "#e6ebe8",
    panel: "#f6f8f7",
    raised: "#ffffff",
    sunken: "#eaefec",
    hover: "#e3e9e6",
    pressed: "#d7dfdb",
    line: "#dce3df",
    edge: "#b9c4be",
    ink: "#121a16",
    ink2: "#46524c",
    ink3: "#5f6c66",
};

const DARK: Neutrals = Neutrals {
    window: "#0b0f0d",
    panel: "#121816",
    raised: "#1c2421",
    sunken: "#0e1311",
    hover: "#212a26",
    pressed: "#2b3631",
    line: "#232d28",
    edge: "#42504a",
    ink: "#ecf2ef",
    ink2: "#b4c0ba",
    ink3: "#8d9a94",
};

/// The neutrals of the light or the dark look, for what draws itself (Nodalia UI).
pub fn neutrals(dark: bool) -> &'static Neutrals {
    if dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// The tokens of the window, over the ones Nodalia Design brings.
pub fn window_css(dark: bool) -> String {
    let n = neutrals(dark);
    let mut root = String::new();
    for (names, value) in [
        (&["window"][..], n.window),
        (&["panel"], n.panel),
        (&["raised", "overlay"], n.raised),
        (&["sunken"], n.sunken),
    ] {
        for name in names {
            root.push_str(&format!("--ndl-color-surface-{name}: {value}; "));
        }
    }
    for (name, value) in [
        ("text-primary", n.ink),
        ("text-secondary", n.ink2),
        ("text-tertiary", n.ink3),
        ("border-subtle", n.line),
        ("border-default", n.edge),
        ("control-bg", n.sunken),
        ("control-bg-hover", n.hover),
        ("control-bg-pressed", n.pressed),
        ("control-field-bg", n.sunken),
    ] {
        root.push_str(&format!("--ndl-color-{name}: {value}; "));
    }
    root.push_str(
        "--ndl-font-family-ui: \"Nodalia Arco\", Inter, \"Adwaita Sans\", sans-serif; \
         --ndl-font-family-display: \"Nodalia Arco\", Inter, \"Adwaita Sans\", sans-serif; ",
    );
    format!(
        ":root {{ {root}}}\n\
         @define-color window_bg_color {};\n@define-color window_fg_color {};\n\
         @define-color view_bg_color {};\n@define-color view_fg_color {};\n\
         @define-color popover_bg_color {};\n@define-color dialog_bg_color {};\n\
         @define-color card_bg_color {};\n@define-color headerbar_bg_color {};\n",
        n.window, n.ink, n.panel, n.ink, n.raised, n.raised, n.raised, n.panel,
    )
}

fn page_set(n: &Neutrals, dark: bool) -> String {
    let shadow = if dark {
        "0 1px 2px rgba(0,0,0,.3),0 12px 32px -16px rgba(0,0,0,.6)"
    } else {
        "0 1px 2px rgba(18,26,22,.05),0 12px 32px -16px rgba(18,26,22,.16)"
    };
    // `--mf`, `--sb`, `--pg` and `--line2` draw the little windows of the preferences.
    let (sb, pg) = if dark {
        (n.raised, n.pressed)
    } else {
        (n.panel, n.raised)
    };
    format!(
        "--bg:{};--fg:{};--muted:{};--card:{};--line:{};--chip:{};--mf:{};--sb:{sb};--pg:{pg};--line2:{};--shadow:{shadow}",
        n.panel,
        n.ink,
        n.ink3,
        if dark { "#19201d" } else { n.raised },
        n.line,
        if dark { n.hover } else { n.sunken },
        n.window,
        n.edge,
    )
}

/// The variables of the browser's own pages, for `data-theme` system, light and dark.
pub fn page_css() -> String {
    let (light, dark) = (page_set(&LIGHT, false), page_set(&DARK, true));
    format!(
        ":root{{color-scheme:light dark;{light}}}\
         @media (prefers-color-scheme:dark){{:root{{{dark}}}}}\
         :root[data-theme=light]{{color-scheme:light;{light}}}\
         :root[data-theme=dark]{{color-scheme:dark;{dark}}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(hex: &str) -> f64 {
        let part = |i: usize| {
            let v = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_text_reads_on_every_surface() {
        for n in [&LIGHT, &DARK] {
            for surface in [n.window, n.panel, n.raised, n.sunken] {
                for ink in [n.ink, n.ink2, n.ink3] {
                    let c = contrast(ink, surface);
                    assert!(c >= 4.5, "{ink} on {surface}: {c:.2}");
                }
            }
        }
    }

    #[test]
    fn the_pages_have_the_three_themes_and_the_window_its_tokens() {
        let page = page_css();
        assert!(page.contains("prefers-color-scheme:dark"));
        assert!(page.contains("[data-theme=light]") && page.contains("[data-theme=dark]"));
        for dark in [false, true] {
            let css = window_css(dark);
            assert!(css.contains("--ndl-color-surface-window") && css.contains("Nodalia Arco"));
        }
    }
}

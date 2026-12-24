//! Brújula's own icon: which of its three drawings the person chose, and showing it in the dock.
//!
//! The choice belongs to the app, not to a profile: every profile shares one launcher.

use base64::Engine as _;
use brujula_core::prefs::AppIconView;
use nodalia_app_icon::{apps::BRUJULA, preference, show_in_system, texts, Style};

/// The page is in Spanish, whatever the desktop's language.
const LANGUAGE: &str = "es";

/// Shows the chosen drawing in the dock and the app menu. Called at every start.
pub fn start() {
    show(preference::style(Some(&crate::paths::root_config_dir())));
}

/// Keeps the drawing picked on the preferences page and shows it.
pub fn choose(key: &str) {
    let Some(style) = Style::from_key(key) else {
        eprintln!("brujula: there is no app icon called {key}");
        return;
    };
    if let Err(why) = preference::set_style(&crate::paths::root_config_dir(), style) {
        eprintln!("brujula: could not save the app icon: {why}");
    }
    show(style);
}

fn show(style: Style) {
    if let Err(why) = show_in_system(&BRUJULA, style) {
        eprintln!("brujula: could not change the app icon: {why}");
    }
}

/// What the choice is called.
pub fn title() -> String {
    texts(LANGUAGE).title.to_owned()
}

/// The drawings, for the preferences page.
pub fn views() -> Vec<AppIconView> {
    let words = texts(LANGUAGE);
    let chosen = preference::style(Some(&crate::paths::root_config_dir()));
    Style::ALL
        .into_iter()
        .map(|style| AppIconView {
            key: style.key().to_owned(),
            name: words.style(style).to_owned(),
            picture: format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(BRUJULA.png(style))
            ),
            chosen: style == chosen,
        })
        .collect()
}

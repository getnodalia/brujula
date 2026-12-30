// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a page alone, taking it to the phone as a code, keeping a copy of it, and the list of
//! shortcuts.

use super::*;

use brujula_core::{cleanurl, commands, reader};
use brujula_nui::dialog::{Button, Dialog, Kind};
use brujula_passkeys::QrMatrix;

/// Shortcuts that are not commands of the Spotlight.
const MORE: [(&str, &str); 9] = [
    ("Buscar o escribir una dirección", "Ctrl+L"),
    ("Cerrar la pestaña", "Ctrl+W"),
    ("Pestaña siguiente", "Ctrl+Tab"),
    ("Pestaña anterior", "Ctrl+Mayús+Tab"),
    ("Ir a la pestaña 1 a 8, o a la última", "Ctrl+1…9"),
    ("Recargar", "Ctrl+R"),
    ("Atrás y adelante", "Alt+← →"),
    ("Cambiar de espacio", "Alt+↑ ↓"),
    ("Preferencias", "Ctrl+,"),
];

/// The page in front, when it is one of the web.
fn web_address(view: &WebView) -> Option<String> {
    let url = view.uri()?.to_string();
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

impl Browser {
    /// Shows the article of the page alone, or the page again.
    pub(super) fn toggle_reader(self: &Rc<Self>) {
        let Some(view) = self.current_view() else {
            return;
        };
        let Some(url) = web_address(&view) else {
            return;
        };
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = view
                .evaluate_javascript_future(reader::EXTRACT, Some("brujula"), None)
                .await
                .map(|v| v.to_str().to_string())
                .unwrap_or_default();
            let Some(b) = this.upgrade() else { return };
            // The page left while it was being read.
            if view.uri().as_deref() != Some(url.as_str()) {
                return;
            }
            if found == "reading" {
                view.reload();
                return;
            }
            let Some(article) = reader::parse(&found) else {
                b.toast.flash(
                    "ndl-book-symbolic",
                    "Esta página no tiene un artículo que leer",
                );
                return;
            };
            let html = {
                let s = b.settings.borrow();
                let theme = match s.appearance.theme {
                    Theme::System => "system",
                    Theme::Light => "light",
                    Theme::Dark => "dark",
                };
                reader::render(&article, &host_of(&url), theme, &s.appearance.accent)
            };
            // The address stays, so reloading brings the page back.
            view.load_alternate_html(&html, &url, None);
        });
    }

    /// The address of the page as a code for the camera of a phone.
    pub(super) fn show_page_qr(self: &Rc<Self>) {
        let Some(url) = self
            .current_view()
            .and_then(|v| self.address_of(&v))
            .filter(|u| brujula_core::drm_embed::web_address(u).is_some())
        else {
            return;
        };
        let url = cleanurl::clean(&url);
        let Some(matrix) = QrMatrix::new(&url) else {
            dialogs::notice(
                &self.window,
                "La dirección es demasiado larga",
                "No cabe en un código QR. Puedes copiar el enlace con Ctrl+Mayús+C.",
            );
            return;
        };
        let body = format!("Apunta con la cámara para abrir {}.", host_of(&url));
        let close = vec![Button::new("Cerrar", Kind::Plain)];
        let view = Dialog::new("Abrir en el teléfono", &body, close, 0, 0);
        dialogs::present(
            &self.window,
            dialogs::with_code(view, &matrix, ""),
            |_, _| {},
        );
    }

    /// Keeps the page, with its pictures, in one file that opens without a connection.
    pub(super) fn save_page(self: &Rc<Self>) {
        let Some(view) = self.current_view() else {
            return;
        };
        if web_address(&view).is_none() {
            return;
        }
        let title = view.title().map(|t| t.to_string()).unwrap_or_default();
        let name: String = title
            .chars()
            .map(|c| {
                if c.is_control() || "/\\:".contains(c) {
                    ' '
                } else {
                    c
                }
            })
            .take(80)
            .collect();
        let name = match name.trim().trim_start_matches('.') {
            "" => "página",
            n => n,
        };
        let dialog = gtk::FileDialog::builder()
            .title("Guardar la página")
            .initial_name(format!("{name}.mhtml"))
            .modal(true)
            .build();
        let this = Rc::downgrade(self);
        let window = self.window.clone();
        glib::spawn_future_local(async move {
            let chosen =
                crate::files::pick(&dialog, Some(window.upcast_ref()), crate::files::Pick::Save);
            let file = match chosen.await {
                Ok(files) => match files.into_iter().next() {
                    Some(file) => file,
                    None => return,
                },
                Err(e)
                    if e.matches(gtk::DialogError::Dismissed)
                        || e.matches(gtk::DialogError::Cancelled) =>
                {
                    return
                }
                Err(e) => {
                    dialogs::notice(&window, "No se pudo guardar la página", e.message());
                    return;
                }
            };
            let saved = view
                .save_to_file_future(&file, webkit6::SaveMode::Mhtml)
                .await;
            let Some(b) = this.upgrade() else { return };
            match saved {
                Ok(()) => b.toast.flash("ndl-drive-symbolic", "Página guardada"),
                Err(e) => dialogs::notice(&b.window, "No se pudo guardar la página", e.message()),
            }
        });
    }

    pub(super) fn show_shortcuts(self: &Rc<Self>) {
        let own = commands::all()
            .iter()
            .filter(|c| !c.shortcut.is_empty())
            .map(|c| (c.title, c.shortcut));
        let rows = MORE
            .into_iter()
            .chain(own)
            .map(|(what, keys)| (what.to_owned(), keys.to_owned()))
            .collect();
        let close = vec![Button::new("Cerrar", Kind::Plain)];
        let view = Dialog::new("Atajos de teclado", "", close, 0, 0).with_list(rows);
        dialogs::present(&self.window, view, |_, _| {});
    }
}

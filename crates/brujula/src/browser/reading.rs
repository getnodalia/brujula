// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading a page alone, taking it to the phone as a code, keeping a copy of it, and the list of
//! shortcuts.

use super::*;

use brujula_core::{cleanurl, commands, reader};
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
        let dialog = ndl::AlertDialog::new(
            Some("Abrir en el teléfono"),
            Some(&format!(
                "Apunta con la cámara para abrir {}.",
                host_of(&url)
            )),
        );
        let code = gtk::DrawingArea::builder()
            .content_width(passkeys::QR_PX)
            .content_height(passkeys::QR_PX)
            .halign(gtk::Align::Center)
            .margin_top(8)
            .build();
        code.set_draw_func(move |_, cr, w, h| passkeys::paint(&matrix, cr, w, h));
        dialog.set_extra_child(Some(&code));
        dialog.add_response("close", "Cerrar");
        dialog.set_default_response(Some("close"));
        dialog.set_close_response("close");
        dialog.present(Some(&self.window));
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
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let own = commands::all()
            .iter()
            .filter(|c| !c.shortcut.is_empty())
            .map(|c| (c.title, c.shortcut));
        for (what, keys) in MORE.into_iter().chain(own) {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            row.add_css_class("brujula-shortcut");
            row.append(
                &gtk::Label::builder()
                    .label(what)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            row.append(
                &gtk::Label::builder()
                    .label(keys)
                    .css_classes(["brujula-keys"])
                    .build(),
            );
            list.append(&row);
        }
        // The dialog scrolls by itself: a list with its own bar would show two.
        list.set_width_request(400);
        let dialog = ndl::AlertDialog::new(Some("Atajos de teclado"), None);
        dialog.set_extra_child(Some(&list));
        dialog.add_response("close", "Cerrar");
        dialog.set_default_response(Some("close"));
        dialog.set_close_response("close");
        dialog.present(Some(&self.window));
    }
}

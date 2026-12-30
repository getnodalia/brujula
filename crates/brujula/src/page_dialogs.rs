// SPDX-License-Identifier: GPL-3.0-or-later
//! What a page asks for with a dialog: its `alert`, `confirm` and `prompt`, the question before
//! leaving it and the name and password of a protected site. WebKit would draw each with GTK;
//! here Nodalia UI draws them, over the page that asked and no other.

use std::cell::RefCell;
use std::rc::Rc;

use brujula_core::pagedialog::{clip, site_of, MESSAGE, REALM};
use brujula_nui::dialog::{Button, Dialog, Kind};
use nodalia_gtk::gtk::{self, glib, prelude::*};
use webkit6::prelude::*;
use webkit6::{
    AuthenticationRequest, Credential, CredentialPersistence, ScriptDialog, ScriptDialogType,
    WebView,
};

use crate::dialogs::{self, Reply};

/// Draws with Nodalia UI what the pages of `view` ask.
pub fn connect(view: &WebView) {
    view.connect_script_dialog(|view, asked| {
        let here = can_show(view);
        if here {
            script(view, asked.clone());
        }
        here
    });
    view.connect_authenticate(|view, asked| {
        let here = can_show(view);
        if here {
            sign_in(view, asked.clone());
        }
        here
    });
}

/// Whether there is somewhere to draw. A dialog of the window would close a popover, such as an
/// extension's: in one, the place has to be inside it.
fn can_show(view: &WebView) -> bool {
    let Some(popover) = view.ancestor(gtk::Popover::static_type()) else {
        return view.root().is_some();
    };
    view.ancestor(gtk::Overlay::static_type())
        .is_some_and(|room| room.is_ancestor(&popover))
}

/// A dialog that is up.
enum Shown {
    Page(dialogs::Over),
    Window(dialogs::Open),
}

impl Shown {
    fn close(&self) {
        match self {
            Self::Page(over) => over.close(),
            Self::Window(open) => open.close(),
        }
    }
}

/// Over the page where it has a place for that, and over its window where it has not.
fn show(view: &WebView, dialog: Dialog, done: impl Fn(usize, &Dialog) + 'static) -> Shown {
    let handle = move |place: usize, dialog: &Dialog| {
        done(place, dialog);
        Reply::Close(Box::new(|| {}))
    };
    if view.ancestor(gtk::Overlay::static_type()).is_some() {
        Shown::Page(dialogs::present_over(view, dialog, handle))
    } else {
        Shown::Window(dialogs::present_with(view, dialog, handle))
    }
}

/// «{site} dice», or without a name for what is not a page of the web.
fn says(site: Option<&str>) -> String {
    match site {
        Some(site) => format!("{site} dice"),
        None => "Esta página dice".to_owned(),
    }
}

/// The site of the page that is there. `view.uri()` is already the next one while the view is on
/// its way somewhere, which would put another site's name on what this one says.
fn committed_site(view: &WebView) -> Option<String> {
    let there = view.back_forward_list()?.current_item()?;
    site_of(&there.uri()?)
}

/// The dialog for what a script asked, with the place of the button that says yes.
fn question(kind: ScriptDialogType, site: Option<&str>, message: &str, initial: &str) -> Dialog {
    let two =
        |no: &str, yes: &str, look| vec![Button::new(no, Kind::Plain), Button::new(yes, look)];
    let body = clip(message, MESSAGE);
    match kind {
        ScriptDialogType::Confirm => Dialog::new(
            &says(site),
            &body,
            two("Cancelar", "Aceptar", Kind::Suggested),
            1,
            0,
        ),
        ScriptDialogType::Prompt => Dialog::new(
            &says(site),
            &body,
            two("Cancelar", "Aceptar", Kind::Suggested),
            1,
            0,
        )
        .with_input(initial, false, MESSAGE),
        // The page's own words are never shown here, as in every browser.
        ScriptDialogType::BeforeUnloadConfirm => Dialog::new(
            "¿Salir de la página?",
            "Puede que haya cambios sin guardar. Si sales, se pierden.",
            two("Quedarme", "Salir", Kind::Destructive),
            0,
            0,
        ),
        _ => Dialog::new(
            &says(site),
            &body,
            vec![Button::new("Aceptar", Kind::Suggested)],
            0,
            0,
        ),
    }
}

fn script(view: &WebView, asked: ScriptDialog) {
    let kind = asked.dialog_type();
    let site = committed_site(view);
    let message = asked.message().unwrap_or_default();
    let initial = if kind == ScriptDialogType::Prompt {
        asked.prompt_get_default_text().unwrap_or_default()
    } else {
        glib::GString::new()
    };
    let dialog = question(kind, site.as_deref(), &message, &initial);

    // Kept until it is answered, or until the page is sent somewhere else.
    let pending = Pending::new(asked);
    let answered = pending.clone();
    let shown = show(view, dialog, move |place, dialog| {
        answered.answer(|asked| match kind {
            ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => {
                asked.confirm_set_confirmed(place == 1);
                asked.close();
            }
            ScriptDialogType::Prompt => {
                if place == 1 {
                    asked.prompt_set_text(dialog.text());
                }
                asked.close();
            }
            _ => asked.close(),
        });
    });
    pending.shown(view, shown);
    let left = pending.clone();
    pending.watch(view.connect_uri_notify(move |_| {
        left.leave(ScriptDialog::close);
    }));
}

fn sign_in(view: &WebView, asked: AuthenticationRequest) {
    let host = asked.host().unwrap_or_default();
    let who = format!("{}:{}", clip(&host, REALM), asked.port());
    let mut body = if asked.is_for_proxy() {
        format!("El proxy {who} pide usuario y contraseña.")
    } else {
        format!("{who} pide usuario y contraseña.")
    };
    if let Some(realm) = asked.realm().filter(|r| !r.is_empty()) {
        body.push_str(&format!("\n«{}»", clip(&realm, REALM)));
    }
    let buttons = vec![
        Button::new("Cancelar", Kind::Plain),
        Button::new("Entrar", Kind::Suggested),
    ];
    // What was saved for this site, to start with.
    let mut saved = asked.proposed_credential();
    let user = saved.as_mut().and_then(Credential::username);
    let password = saved.as_mut().and_then(Credential::password);
    let mut dialog = Dialog::new("Iniciar sesión", &body, buttons, 1, 0)
        .with_field(user.as_deref().unwrap_or(""), "Usuario", false)
        .with_field(password.as_deref().unwrap_or(""), "Contraseña", true);
    if asked.can_save_credentials() {
        dialog = dialog.with_check("Recordar la contraseña", false);
    }
    if asked.is_retry() {
        // Empty again, with the keyboard in the first.
        dialog.refuse("El usuario o la contraseña no son correctos.", true);
    }

    let pending = Pending::new(asked.clone());
    let answered = pending.clone();
    let shown = show(view, dialog, move |place, dialog| {
        answered.answer(|asked| {
            if place == 1 {
                let keep = if dialog.checked() {
                    CredentialPersistence::Permanent
                } else {
                    CredentialPersistence::ForSession
                };
                let credential = Credential::new(dialog.text_of(0), dialog.text_of(1), keep);
                asked.authenticate(Some(&credential));
            } else {
                asked.cancel();
            }
        });
    });
    pending.shown(view, shown);
    let dropped = pending.clone();
    asked.connect_cancelled(move |_| dropped.leave(|_| {}));
}

/// What WebKit waits for an answer to, and the dialog that is asking for it. It is answered
/// once, whoever gets there first.
struct Pending<T>(Rc<Waiting<T>>);

struct Waiting<T> {
    asked: RefCell<Option<T>>,
    shown: RefCell<Option<Shown>>,
    view: glib::WeakRef<WebView>,
    watch: RefCell<Option<glib::SignalHandlerId>>,
}

impl<T> Clone for Pending<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> Pending<T> {
    fn new(asked: T) -> Self {
        Self(Rc::new(Waiting {
            asked: RefCell::new(Some(asked)),
            shown: RefCell::new(None),
            view: glib::WeakRef::new(),
            watch: RefCell::new(None),
        }))
    }

    fn shown(&self, view: &WebView, shown: Shown) {
        self.0.view.set(Some(view));
        self.0.shown.replace(Some(shown));
    }

    fn watch(&self, id: glib::SignalHandlerId) {
        self.0.watch.replace(Some(id));
    }

    /// The person answered: the dialog goes by itself.
    fn answer(&self, with: impl FnOnce(&mut T)) {
        let asked = self.0.asked.borrow_mut().take();
        if let Some(mut asked) = asked {
            self.unwatch();
            self.0.shown.take();
            with(&mut asked);
        }
    }

    /// It no longer needs an answer: the dialog is taken away.
    fn leave(&self, with: impl FnOnce(&T)) {
        let asked = self.0.asked.borrow_mut().take();
        if let Some(asked) = asked {
            self.unwatch();
            if let Some(shown) = self.0.shown.take() {
                shown.close();
            }
            with(&asked);
        }
    }

    fn unwatch(&self) {
        let watch = self.0.watch.take();
        if let (Some(id), Some(view)) = (watch, self.0.view.upgrade()) {
            view.disconnect(id);
        }
    }
}

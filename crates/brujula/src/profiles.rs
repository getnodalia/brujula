//! The profiles of this computer: where they are kept, who is asked for at launch ("¿Quién
//! navega?", like a streaming service) and how a password is asked for.

use std::cell::RefCell;
use std::rc::Rc;

use brujula_core::avatars;
use brujula_core::profiles::{Profile, Profiles};
use brujula_nui::look::Look;
use brujula_nui::who;
use nodalia_gtk as ndl;
use nodalia_gtk::gtk;
use nodalia_gtk::gtk::gdk_pixbuf::Pixbuf;
use nodalia_gtk::gtk::gio;
use nodalia_gtk::gtk::prelude::*;

use crate::dialogs;
use crate::frame;
use crate::nui;
use crate::paths;
use crate::popup::Popup;

pub fn load() -> Profiles {
    std::fs::read_to_string(paths::profiles_file())
        .map(|t| Profiles::from_json(&t))
        .unwrap_or_default()
}

/// Saved readable only by their owner: the file holds the hashes of the passwords.
pub fn save(profiles: &Profiles) -> std::io::Result<()> {
    paths::write_private(&paths::profiles_file(), &profiles.to_json())
}

/// The chooser is shown when there is more than one person, or when the only profile has a
/// password.
pub fn needs_chooser(profiles: &Profiles) -> bool {
    profiles.list().len() > 1 || profiles.list().iter().any(|p| p.has_lock())
}

/// Writes the avatar to a file the pictures of the chooser can read.
fn avatar_file(id: &str) -> std::path::PathBuf {
    let avatar = avatars::get(id);
    let dir = paths::root_cache_dir().join("avatars");
    let file = dir.join(format!("{}.svg", avatar.id));
    let svg = avatar.svg(96);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(svg.as_str()) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&file, svg);
    }
    file
}

/// Asks for the password of a profile until it is right or the person gives up, then runs `ok`.
pub fn unlock<P>(parent: &P, profiles: Rc<Profiles>, id: String, wrong: bool, ok: Rc<dyn Fn()>)
where
    P: IsA<gtk::Widget> + Clone + 'static,
{
    let Some(profile) = profiles.get(&id) else {
        return;
    };
    if !profile.has_lock() {
        ok();
        return;
    }
    let body = if wrong {
        "Esa contraseña no es correcta. Inténtalo de nuevo."
    } else {
        "Escribe la contraseña de este perfil para entrar."
    };
    let heading = format!("Perfil de {}", profile.name);
    let again = parent.clone();
    dialogs::ask_secret(parent, &heading, body, "Entrar", move |password| {
        if profiles.check(&id, &password) {
            ok();
        } else {
            unlock(&again, profiles.clone(), id.clone(), true, ok.clone());
        }
    });
}

/// The cards of the profiles, drawn by Nodalia UI, and what picking one does.
fn cards(
    window: &ndl::ApplicationWindow,
    app: &gtk::Application,
    profiles: Rc<Profiles>,
    chosen: Rc<RefCell<Option<String>>>,
) -> Rc<Popup> {
    let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
    let look = Look::new(ndl::StyleManager::default().is_dark(), "", still);
    let tip = Rc::new(RefCell::new(None));
    let hinted = tip.clone();
    let shown = profiles.clone();
    let mut faces = Vec::new();
    let (window, app) = (window.downgrade(), app.clone());
    let popup = Popup::new(
        look,
        move |ui, look| {
            if faces.is_empty() {
                faces = shown.list().iter().map(|p| face(ui.ctx(), p)).collect();
            }
            who::ui(ui, look, &faces, &mut hinted.borrow_mut())
        },
        move |outcome, surface| {
            let Some(window) = window.upgrade() else {
                return;
            };
            match outcome {
                who::Outcome::Pick(place) => {
                    let Some(id) = profiles.list().get(place).map(|p| p.id.clone()) else {
                        return;
                    };
                    let (chosen, app) = (chosen.clone(), app.clone());
                    unlock(
                        &window,
                        profiles.clone(),
                        id.clone(),
                        false,
                        Rc::new(move || {
                            *chosen.borrow_mut() = Some(id.clone());
                            app.quit();
                        }),
                    );
                }
                who::Outcome::Close => window.close(),
                who::Outcome::Move => frame::begin_move(window.upcast_ref(), surface),
            }
        },
    );
    crate::popup::hint(&popup.surface.area, &tip);
    popup
}

/// A profile as its card shows it, with its picture sent to the card.
fn face(ctx: &egui::Context, profile: &Profile) -> who::Face {
    let picture = Pixbuf::from_file_at_size(avatar_file(&profile.avatar), 192, 192)
        .ok()
        .map(|p| nui::upload(ctx, &nui::texture_of(&p)));
    who::Face {
        name: profile.name.clone(),
        locked: profile.has_lock(),
        picture,
    }
}

/// Shows who is browsing and returns the profile picked, or `None` if the window was closed.
pub fn choose(profiles: Profiles) -> Option<String> {
    let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let app = gtk::Application::builder()
        .application_id(format!("{}.Chooser", paths::APP_ID))
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(|_| {
        ndl::init();
        crate::fonts::install();
        crate::icons::install();
        crate::browser::install_css();
    });
    let profiles = Rc::new(profiles);
    {
        let chosen = chosen.clone();
        app.connect_activate(move |app| {
            let window = ndl::ApplicationWindow::new(app);
            window.set_title(Some("Brújula"));
            window.set_default_size(720, 520);
            window.set_icon_name(Some(paths::APP_ID));
            let cards = cards(&window, app, profiles.clone(), chosen.clone());
            window.set_content(Some(&cards.surface.root));
            window.present();
            cards.surface.focus();
            // Kept as long as the window is.
            window.connect_destroy(move |_| {
                let _ = &cards;
            });
        });
    }
    app.run_with_args::<&str>(&[]);
    let id = chosen.borrow().clone();
    id
}

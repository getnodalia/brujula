//! Web apps: one site in a window of its own, started with `brujula --webapp <id>`.
//!
//! Each app is its own process with its own profile (cookies, storage and cache apart from the
//! browser and from the other apps), its own application id (so the launcher and the dock tell
//! it from the browser) and the ad blocker. It has no tabs and no address bar: the links of its
//! own site stay in the window, any other goes to the default browser.

use std::cell::RefCell;
use std::rc::Rc;

use brujula_core::settings::Settings;
use brujula_core::webapps::{self, WebApp, Webapps};
use brujula_nui::floating;
use brujula_nui::look::Look;
use brujula_nui::titlebar;
use gtk::gdk;
use gtk::gio;
use gtk::glib;
use ndl::gtk;
use nodalia_gtk as ndl;
use webkit6::prelude::*;
use webkit6::{
    LoadEvent, NavigationPolicyDecision, NavigationType, NetworkSession, PolicyDecisionType,
    UserContentManager, UserMediaPermissionRequest, WebView,
};

use crate::dialogs;
use crate::filters::Filters;
use crate::frame;
use crate::icons;
use crate::notify::Notifier;
use crate::nui::Surface;
use crate::paths;
use crate::popup::Popup;

pub fn registry() -> Webapps {
    std::fs::read_to_string(paths::webapps_file())
        .map(|t| Webapps::from_json(&t))
        .unwrap_or_default()
}

pub fn save_registry(w: &Webapps) -> std::io::Result<()> {
    paths::write_atomic(&paths::webapps_file(), &w.to_json())
}

fn launcher_path(id: &str) -> std::path::PathBuf {
    glib::user_data_dir()
        .join("applications")
        .join(format!("brujula-webapp-{id}.desktop"))
}

fn icon_path(id: &str) -> std::path::PathBuf {
    paths::webapp_data_dir(id).join("icon.png")
}

/// How the launcher starts the browser: the AppImage itself when that is what is running.
fn launcher_exe() -> String {
    std::env::var("APPIMAGE")
        .ok()
        .filter(|p| p.starts_with('/'))
        .unwrap_or_else(|| "brujula".to_owned())
}

/// Writes the launcher entry of an app; the icon is the favicon when there is one.
pub fn write_launcher(app: &WebApp) -> std::io::Result<()> {
    let icon = if icon_path(&app.id).exists() {
        icon_path(&app.id).to_string_lossy().into_owned()
    } else {
        paths::APP_ID.to_owned()
    };
    let text = webapps::desktop_entry(app, &launcher_exe(), &icon, paths::APP_ID);
    paths::write_atomic(&launcher_path(&app.id), &text)
}

/// Keeps the icon of a site for its launcher, on a rounded square (see `tile`).
pub fn save_icon(app: &WebApp, texture: &gdk::Texture) {
    let path = icon_path(&app.id);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if crate::tile::write_tile(texture, &path).is_ok() {
        let _ = write_launcher(app);
    }
}

/// Deletes an app: its launcher, its profile and its place in the list.
pub fn remove(id: &str) {
    let mut w = registry();
    w.remove(id);
    let _ = save_registry(&w);
    let _ = std::fs::remove_file(launcher_path(id));
    let _ = std::fs::remove_dir_all(paths::webapp_data_dir(id));
    let _ = std::fs::remove_dir_all(paths::webapp_cache_dir(id));
}

/// Starts an app in a process of its own.
pub fn launch(id: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let child = std::process::Command::new(exe)
        .arg("--webapp")
        .arg(id)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut c) = child {
        std::thread::spawn(move || {
            let _ = c.wait();
        });
    }
}

/// Runs the app `id` until its window closes.
pub fn run(id: &str) -> glib::ExitCode {
    let Some(app) = registry().get(id).cloned() else {
        eprintln!("brujula: there is no web app «{id}»");
        return glib::ExitCode::FAILURE;
    };
    glib::set_prgname(Some("brujula"));
    glib::set_application_name(&app.name);
    let gapp = gtk::Application::builder()
        .application_id(webapps::app_id(paths::APP_ID, &app.id))
        .build();
    gapp.connect_startup(|app| {
        ndl::init();
        crate::fonts::install();
        icons::install();
        crate::browser::install_css();
        app.set_accels_for_action("win.back", &["<Alt>Left"]);
        app.set_accels_for_action("win.forward", &["<Alt>Right"]);
        app.set_accels_for_action("win.reload", &["<Ctrl>r", "F5"]);
    });
    // What the window needs to outlive the call that builds it.
    type Kept = (Rc<Filters>, Rc<Notifier>, Rc<Popup>);
    let holder: Rc<RefCell<Option<Kept>>> = Rc::new(RefCell::new(None));
    gapp.connect_activate(move |gapp| {
        if let Some(w) = gapp.active_window() {
            w.present();
            return;
        }
        *holder.borrow_mut() = Some(present(gapp, &app));
    });
    gapp.run_with_args(&["brujula"])
}

fn present(gapp: &gtk::Application, app: &WebApp) -> (Rc<Filters>, Rc<Notifier>, Rc<Popup>) {
    let settings = std::fs::read_to_string(paths::settings_file())
        .map(|t| Settings::from_json(&t))
        .unwrap_or_default();
    let session = NetworkSession::new(
        Some(&paths::webapp_data_dir(&app.id).to_string_lossy()),
        Some(&paths::webapp_cache_dir(&app.id).to_string_lossy()),
    );
    if let Some(dm) = session.website_data_manager() {
        dm.set_favicons_enabled(true);
    }
    crate::browser::keep_cookies(&session, &paths::webapp_cookies_file(&app.id));
    let ucm = UserContentManager::new();
    crate::fonts::mend_emoji(&ucm);
    let filters = Filters::new(ucm.clone());
    filters.set_allow(settings.allowlist.clone());
    let view = WebView::builder()
        .network_session(&session)
        .user_content_manager(&ucm)
        .hexpand(true)
        .vexpand(true)
        .build();
    crate::browser::harden_settings(&view);
    crate::files::connect(&view);
    // WhatsApp, Outlook and a few more refuse a WebKit on Linux: they hear what they accept.
    crate::browser::say_who_to(&view, &app.url, true);
    view.connect_load_changed(|v, _| {
        if let Some(uri) = v.uri() {
            crate::browser::say_who_to(v, &uri, true);
        }
    });

    // The look the user chose for the browser: theme and accent.
    apply_look(&settings);
    let win = ndl::ApplicationWindow::new(gapp);
    win.set_title(Some(&app.name));
    win.set_default_size(1100, 760);
    let bar = title_bar(&win, &view, &settings.appearance.accent, &app.name);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&bar.surface.root);
    // Where the dialogs of the page go, over it and not over the title bar.
    let page = gtk::Overlay::new();
    page.set_child(Some(&view));
    content.append(&page);
    win.set_content(Some(&content));

    // Notifications: asked about once, kept in the profile of this app.
    let notifier = Notifier::new(
        gapp,
        &win,
        Some(paths::webapp_data_dir(&app.id).join("site-permissions.json")),
        "Se recuerda para esta aplicación.",
    );
    {
        let win = win.clone();
        notifier.attach(&view, Rc::new(move |_| win.present()));
    }

    for (name, f) in [
        (
            "back",
            Box::new(|v: &WebView| v.go_back()) as Box<dyn Fn(&WebView)>,
        ),
        ("forward", Box::new(|v: &WebView| v.go_forward())),
        ("reload", Box::new(reload)),
    ] {
        let a = gio::SimpleAction::new(name, None);
        let v = view.clone();
        a.connect_activate(move |_, _| f(&v));
        win.add_action(&a);
    }

    {
        let (win, name) = (win.clone(), app.name.clone());
        view.connect_title_notify(move |v| {
            let t = v.title().map(|t| t.to_string()).unwrap_or_default();
            win.set_title(Some(if t.is_empty() { &name } else { &t }));
        });
    }
    {
        let filters = filters.clone();
        view.connect_load_changed(move |v, ev| {
            if ev == LoadEvent::Finished {
                crate::browser::hide_elements(&filters, v);
            }
        });
    }
    {
        // The first favicon becomes the icon of the launcher.
        let app = app.clone();
        view.connect_favicon_notify(move |v| {
            if let Some(tex) = v.favicon() {
                if !icon_path(&app.id).exists() {
                    save_icon(&app, &tex);
                }
            }
        });
    }
    {
        let home = app.url.clone();
        view.connect_decide_policy(move |v, decision, kind| {
            if crate::save_download::unshown(decision, kind) {
                return true;
            }
            if kind != PolicyDecisionType::NavigationAction
                && kind != PolicyDecisionType::NewWindowAction
            {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<NavigationPolicyDecision>() else {
                return false;
            };
            let Some(action) = nav.navigation_action() else {
                return false;
            };
            let uri = action
                .request()
                .and_then(|r| r.uri())
                .map(|u| u.to_string())
                .unwrap_or_default();
            crate::browser::say_who_to(v, &uri, action.is_user_gesture() || action.is_redirect());
            let web = uri.starts_with("https://") || uri.starts_with("http://");
            let mail = uri.starts_with("mailto:") || uri.starts_with("tel:");
            let new_window = kind == PolicyDecisionType::NewWindowAction;
            let clicked = action.navigation_type() == NavigationType::LinkClicked;
            if web && webapps::same_site(&home, &uri) {
                if new_window {
                    decision.ignore();
                    v.load_uri(&uri);
                    return true;
                }
                return false;
            }
            if web && (new_window || clicked) || mail {
                decision.ignore();
                let _ = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE);
                return true;
            }
            false
        });
    }
    {
        let win = win.clone();
        view.connect_permission_request(move |_, request| {
            let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else {
                request.deny();
                return true;
            };
            let Some(what) = crate::browser::media_wording(media) else {
                request.deny();
                return true;
            };
            let request = request.clone();
            dialogs::ask(
                &win,
                &format!("¿Permitir usar {what}?"),
                "Solo mientras esta aplicación esté abierta.",
                &[
                    dialogs::Choice::plain("deny", "No permitir"),
                    dialogs::Choice::suggested("allow", "Permitir"),
                ],
                "deny",
                "deny",
                move |choice| {
                    if choice == "allow" {
                        request.allow();
                    } else {
                        request.deny();
                    }
                },
            );
            true
        });
    }
    // Downloads: the Downloads folder, cleaned names, a program only if the person says so.
    {
        let win = win.clone();
        session.connect_download_started(move |_, download| {
            let win = win.clone();
            download.connect_decide_destination(move |d, suggested| {
                crate::save_download::decide(&win, d, suggested, |_| {});
                true
            });
        });
    }

    win.present();
    let url = app.url.clone();
    let blocker = filters.clone();
    let on = settings.adblock_enabled;
    glib::spawn_future_local(async move {
        if on {
            blocker.load_compiled().await;
        }
        view.load_uri(&url);
    });
    (filters, notifier, bar)
}

/// Theme and accent of the browser's preferences; «Sistema» follows the desktop.
fn apply_look(settings: &Settings) {
    use brujula_core::settings::{text_on, Theme};
    let a = &settings.appearance;
    let style = ndl::StyleManager::default();
    let desktop_dark = gtk::Settings::default()
        .is_some_and(|s| s.gtk_interface_color_scheme() == gtk::InterfaceColorScheme::Dark);
    let dark = match a.theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => desktop_dark,
    };
    match a.theme {
        Theme::Light => style.set_color_scheme(ndl::ColorScheme::ForceLight),
        Theme::Dark => style.set_color_scheme(ndl::ColorScheme::ForceDark),
        Theme::System => {}
    }
    // WebKit answers `prefers-color-scheme` from this GTK setting, so the sites follow it.
    if let Some(settings) = gtk::Settings::default() {
        #[allow(deprecated)]
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
    style.set_accent(Some((&a.accent, text_on(&a.accent))));
}

/// The bar over the page, drawn by Nodalia UI: moving through pages, the title and the window's
/// buttons.
fn title_bar(win: &ndl::ApplicationWindow, view: &WebView, accent: &str, name: &str) -> Rc<Popup> {
    let model = Rc::new(RefCell::new(titlebar::Model {
        title: name.to_owned(),
        maximized: win.is_maximized(),
        ..titlebar::Model::default()
    }));
    let style = ndl::StyleManager::default();
    let accent = accent.to_owned();
    let look = move |style: &ndl::StyleManager| {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        Look::new(style.is_dark(), &accent, still)
    };
    // The dialogs of the app look like its bar.
    dialogs::set_look(look(&style));
    let tip = Rc::new(RefCell::new(None));
    let (shown, hinted) = (model.clone(), tip.clone());
    let (window, page) = (win.downgrade(), view.downgrade());
    let bar = Popup::new(
        look(&style),
        move |ui, look| titlebar::ui(ui, look, &shown.borrow(), &mut hinted.borrow_mut()),
        move |outcome, surface| {
            if let (Some(window), Some(page)) = (window.upgrade(), page.upgrade()) {
                bar_did(window.upcast_ref(), &page, outcome, surface);
            }
        },
    );
    crate::popup::hint(&bar.surface.area, &tip);
    // A press on the bar leaves the keyboard in the page.
    bar.surface.area.set_focusable(false);
    bar.surface
        .root
        .set_size_request(-1, titlebar::HEIGHT as i32);
    bar.surface.root.set_vexpand(false);

    // What the bar says follows the page and the window.
    let change = {
        let surface = Rc::downgrade(&bar.surface);
        move |set: &dyn Fn(&mut titlebar::Model)| {
            set(&mut model.borrow_mut());
            if let Some(surface) = surface.upgrade() {
                surface.redraw();
            }
        }
    };
    {
        let change = change.clone();
        win.connect_title_notify(move |w| {
            let title = w.title().unwrap_or_default().to_string();
            change(&|m| m.title.clone_from(&title));
        });
    }
    {
        let change = change.clone();
        win.connect_maximized_notify(move |w| change(&|m| m.maximized = w.is_maximized()));
    }
    let nav = {
        let change = change.clone();
        move |v: &WebView| {
            change(&|m| {
                m.back = v.can_go_back();
                m.forward = v.can_go_forward();
                m.loading = v.is_loading();
            });
        }
    };
    {
        let nav = nav.clone();
        view.connect_load_changed(move |v, _| nav(v));
    }
    {
        let nav = nav.clone();
        view.connect_is_loading_notify(move |v| nav(v));
    }
    // A page that changes its own history (an app of one page) loads nothing.
    view.connect_uri_notify(move |v| nav(v));
    {
        let bar = Rc::downgrade(&bar);
        style.connect_dark_notify(move |style| {
            if let Some(bar) = bar.upgrade() {
                dialogs::set_look(look(style));
                bar.set_look(look(style));
            }
        });
    }
    bar
}

fn bar_did(window: &gtk::Window, view: &WebView, outcome: titlebar::Outcome, from: &Rc<Surface>) {
    use floating::Outcome as Window;
    let title = |setting| {
        // A window manager without a menu of its own shows none here.
        frame::title_click(window, setting, from);
    };
    match outcome {
        titlebar::Outcome::Back => view.go_back(),
        titlebar::Outcome::Forward => view.go_forward(),
        titlebar::Outcome::Reload => reload(view),
        titlebar::Outcome::Window(does) => match does {
            Window::Minimize => window.minimize(),
            Window::Maximize if window.is_maximized() => window.unmaximize(),
            Window::Maximize => window.maximize(),
            Window::Close => window.close(),
            Window::MoveWindow => frame::begin_move(window, from),
            Window::TitleDoubleClick => title("gtk-titlebar-double-click"),
            Window::TitleMiddleClick => title("gtk-titlebar-middle-click"),
            Window::TitleRightClick => title("gtk-titlebar-right-click"),
            // The bar has no sidebar and offers nothing of the page.
            Window::ToggleSidebar | Window::PageAction => {}
        },
    }
}

fn reload(view: &WebView) {
    if view.is_loading() {
        view.stop_loading();
    } else {
        view.reload();
    }
}

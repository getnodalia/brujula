// SPDX-License-Identifier: GPL-3.0-or-later
//! What a title bar that Nodalia UI draws does to its window: GTK has no hand in it.

use std::rc::Rc;

use nodalia_gtk::gtk::{self, gdk, prelude::*};

use crate::nui::Surface;

/// A press on the empty part of the bar became a drag: the window manager moves `window`.
pub fn begin_move(window: &gtk::Window, from: &Rc<Surface>) {
    let toplevel = window.surface().and_downcast::<gdk::Toplevel>();
    let (Some(toplevel), Some(press)) = (toplevel, from.press()) else {
        return;
    };
    if let (Some(device), Some((x, y))) = (press.device(), press.position()) {
        toplevel.begin_move(&device, 1, x, y, press.time());
        // The window manager has the pointer now; the release will not come here.
        from.let_go();
    }
}

/// A click on the empty part of the bar: does what the desktop says in `setting` it does. True
/// when that is the window's menu and the window manager has none to show.
pub fn title_click(window: &gtk::Window, setting: &str, from: &Rc<Surface>) -> bool {
    let does = gtk::Settings::default()
        .and_then(|s| s.property::<Option<String>>(setting))
        .unwrap_or_default();
    let toplevel = window.surface().and_downcast::<gdk::Toplevel>();
    match does.as_str() {
        "toggle-maximize" | "toggle-maximize-horizontally" | "toggle-maximize-vertically" => {
            if window.is_maximized() {
                window.unmaximize();
            } else {
                window.maximize();
            }
        }
        "minimize" => window.minimize(),
        "lower" => {
            if let Some(t) = toplevel {
                t.lower();
            }
        }
        "menu" => {
            if let (Some(t), Some(event)) = (toplevel, from.press()) {
                return !t.show_window_menu(event);
            }
        }
        _ => {}
    }
    false
}

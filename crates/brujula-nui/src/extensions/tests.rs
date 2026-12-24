// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::Key;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness() -> (Harness<'static>, Seen) {
    let row = |id: &str, name: &str, badge: &str, usable| Row {
        id: id.to_owned(),
        name: name.to_owned(),
        badge: badge.to_owned(),
        usable,
        icon: None,
    };
    let rows = [
        row("a", "Traductor", "3", true),
        row("b", "Solo en las páginas", "", false),
    ];
    let seen = Seen::default();
    let shown = seen.clone();
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(size(rows.iter().map(|r| r.name.as_str())))
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            if let Some(outcome) = ui(view, &look, &rows) {
                shown.borrow_mut().push(outcome);
            }
        });
    (h, seen)
}

#[test]
fn an_extension_with_something_to_do_opens_and_the_rest_do_not() {
    let (mut h, seen) = harness();
    h.run_steps(3);
    h.get_by_label("Solo en las páginas").click();
    h.run_steps(3);
    assert!(seen.borrow().is_empty());
    for name in ["Traductor, 3", "Administrar extensiones"] {
        h.get_by_label(name).click();
        h.run_steps(3);
    }
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(
        *seen.borrow(),
        [
            Outcome::Open("a".to_owned()),
            Outcome::Manage,
            Outcome::Close
        ]
    );
}

#[test]
fn a_long_name_widens_the_list_up_to_a_point() {
    let short = size(["Traductor"].into_iter());
    let long = size(["Sin botón, con un nombre muy largo que no cabe en la lista"].into_iter());
    let endless = size(["Un nombre ".repeat(30).as_str()].into_iter());
    assert_eq!((short.x, endless.x), (WIDTH, WIDEST));
    assert!(long.x > short.x && long.x <= WIDEST);
    assert_eq!(short.y, long.y);
}

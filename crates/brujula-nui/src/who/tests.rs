// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::Key;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn harness(names: &[&str]) -> (Harness<'static>, Rc<RefCell<Vec<Outcome>>>) {
    let faces: Vec<Face> = names
        .iter()
        .enumerate()
        .map(|(i, name)| Face {
            name: (*name).to_owned(),
            locked: i == 1,
            picture: None,
        })
        .collect();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(vec2(720.0, 520.0))
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            let mut tip = None;
            if let Some(outcome) = ui(view, &look, &faces, &mut tip) {
                shown.borrow_mut().push(outcome);
            }
        });
    (h, seen)
}

#[test]
fn a_card_picks_its_profile_and_says_when_it_has_a_password() {
    let (mut h, seen) = harness(&["Personal", "Trabajo", "Niños"]);
    h.run_steps(3);
    h.get_by_label(HEADING);
    for name in ["Niños", "Trabajo, con contraseña", "Cerrar"] {
        h.get_by_label(name).click();
        h.run_steps(3);
    }
    assert_eq!(
        *seen.borrow(),
        [Outcome::Pick(2), Outcome::Pick(1), Outcome::Close]
    );
}

#[test]
fn the_keyboard_picks_a_profile() {
    let (mut h, seen) = harness(&["Personal", "Trabajo"]);
    h.run_steps(3);
    h.key_press(Key::Tab);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Pick(0)]);
}

#[test]
fn many_profiles_go_four_to_a_row() {
    let names: Vec<String> = (1..=12).map(|i| format!("Perfil {i}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut h, _) = harness(&names);
    h.run_steps(3);
    let at = |name: &str| h.get_by_label(name).rect();
    assert_eq!(at("Perfil 1").top(), at("Perfil 4").top());
    assert!(at("Perfil 5").top() > at("Perfil 4").bottom());
    // Those below the window are there too, to scroll to.
    h.get_by_label("Perfil 12");
}

// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn harness(editor: SpaceEditor) -> (Harness<'static>, Rc<RefCell<Vec<Outcome>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let mut editor = editor;
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder().with_size(size()).build_ui(move |ui| {
        if !ready {
            ui.ctx().set_fonts(fonts.clone());
            look.apply(ui.ctx());
            ready = true;
            ui.ctx().request_repaint();
            return;
        }
        if let Some(outcome) = editor.ui(ui, &look) {
            shown.borrow_mut().push(outcome);
        }
    });
    (h, seen)
}

fn saved(name: &str, icon: &str, color: &str) -> Outcome {
    Outcome::Save {
        name: name.to_owned(),
        icon: icon.to_owned(),
        color: color.to_owned(),
    }
}

#[test]
fn a_name_an_icon_and_a_colour_are_saved() {
    let (mut h, seen) = harness(SpaceEditor::new("Casa", "home", "", true));
    h.run_steps(3);
    let other = brujula_core::icons::all()
        .iter()
        .find(|i| i.id != "home")
        .expect("more than one icon");
    h.get_by_label(other.label).click();
    h.run_steps(2);
    h.get_by_label(PALETTE[1]).click();
    h.run_steps(2);
    h.get_by_label("Guardar").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), vec![saved("Casa", other.id, PALETTE[1])]);
}

#[test]
fn enter_saves_and_the_name_has_a_limit() {
    let (mut h, seen) = harness(SpaceEditor::new("", "no-such-icon", "", true));
    h.run_steps(3);
    h.event(Event::Text("a".repeat(40)));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(
        *seen.borrow(),
        vec![saved(&"a".repeat(NAME), brujula_core::icons::DEFAULT, "")]
    );
}

#[test]
fn everything_fits_and_the_last_space_stays() {
    let (mut h, seen) = harness(SpaceEditor::new("Casa", "home", "", false));
    h.run_steps(3);
    // From the name to the last button is what the popover has room for.
    let tall =
        h.get_by_label("Eliminar espacio").rect().bottom() - h.get_by_label("Nombre").rect().top();
    assert!((tall - (size().y - 2.0 * MARGIN)).abs() <= 0.5, "{tall}");
    for choice in brujula_core::icons::all() {
        assert!(h.query_by_label(choice.label).is_some(), "{}", choice.id);
    }
    h.get_by_label("Eliminar espacio").click();
    h.run_steps(2);
    assert!(seen.borrow().is_empty());
    h.key_press_modifiers(Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(*seen.borrow(), vec![Outcome::Close]);
}

#[test]
fn a_space_can_be_removed_when_there_are_more() {
    let (mut h, seen) = harness(SpaceEditor::new("Casa", "home", "", true));
    h.run_steps(3);
    h.get_by_label("Eliminar espacio").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), vec![Outcome::Delete]);
}

#[test]
fn every_colour_of_the_palette_has_a_swatch() {
    let (mut h, seen) = harness(SpaceEditor::new("Casa", "home", "", true));
    h.run_steps(3);
    for colour in PALETTE {
        assert!(Color32::from_hex(colour).is_ok(), "{colour}");
        h.get_by_label(colour).click();
        h.run_steps(2);
        h.get_by_label("Guardar").click();
        h.run_steps(2);
        assert_eq!(seen.borrow().last(), Some(&saved("Casa", "home", colour)));
    }
}

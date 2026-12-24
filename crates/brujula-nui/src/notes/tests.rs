// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

#[derive(Default)]
struct Seen {
    outcomes: Vec<Outcome>,
    copied: Vec<String>,
}

const TITLE: &str = "Notas · Casa";

fn harness(text: &str) -> (Harness<'static>, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let shown = seen.clone();
    let mut notes = Notes::new(text);
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder().with_size(SIZE).build_ui(move |ui| {
        if !ready {
            ui.ctx().set_fonts(fonts.clone());
            look.apply(ui.ctx());
            ready = true;
            ui.ctx().request_repaint();
            return;
        }
        if let Some(outcome) = notes.ui(ui, &look, TITLE) {
            shown.borrow_mut().outcomes.push(outcome);
        }
        ui.ctx().output(|o| {
            for command in &o.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    shown.borrow_mut().copied.push(text.clone());
                }
            }
        });
    });
    (h, seen)
}

#[test]
fn what_is_written_is_said_and_enter_makes_a_line() {
    let (mut h, seen) = harness("pan");
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(2);
    h.event(Event::Text("mapas".to_owned()));
    h.run_steps(2);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Changed("pan\nmapas".to_owned()))
    );
}

#[test]
fn escape_closes() {
    let (mut h, seen) = harness("");
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(seen.borrow().outcomes, vec![Outcome::Close]);
}

#[test]
fn the_right_button_offers_the_editing_commands_and_the_field_keeps_the_keyboard() {
    let (mut h, seen) = harness("Comprar pan");
    h.run_steps(3);
    let at = h.get_by_label(TITLE).rect().center();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    for name in ["Cortar", "Copiar", "Pegar", "Seleccionar todo"] {
        assert!(h.query_by_label(name).is_some(), "{name}");
    }
    h.get_by_label("Seleccionar todo").click();
    h.run_steps(3);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Edit(Edit::SelectAll))
    );
    // The browser hands it back as Ctrl+A, then Copy: the field carries both out.
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(Event::Copy);
    h.run_steps(2);
    assert_eq!(
        seen.borrow().copied.last().map(String::as_str),
        Some("Comprar pan")
    );
}

#[test]
fn opening_the_menu_keeps_what_is_selected() {
    let (mut h, seen) = harness("Comprar pan");
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    let at = h.get_by_label(TITLE).rect().center();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    h.get_by_label("Copiar").click();
    h.run_steps(3);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Edit(Edit::Copy))
    );
    h.event(Event::Copy);
    h.run_steps(2);
    assert_eq!(
        seen.borrow().copied.last().map(String::as_str),
        Some("Comprar pan")
    );
}

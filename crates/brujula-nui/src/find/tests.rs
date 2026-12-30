// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness() -> (Harness<'static>, Seen, Rc<RefCell<Find>>) {
    let find = Rc::new(RefCell::new(Find::default()));
    find.borrow_mut().open();
    let seen = Seen::default();
    let (shown, drawn) = (seen.clone(), find.clone());
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder().with_size(size()).build_ui(move |view| {
        if !ready {
            view.ctx().set_fonts(fonts.clone());
            look.apply(view.ctx());
            ready = true;
            view.ctx().request_repaint();
            return;
        }
        if let Some(outcome) = drawn.borrow_mut().ui(view, &look) {
            shown.borrow_mut().push(outcome);
        }
    });
    (h, seen, find)
}

fn write(h: &mut Harness<'_>, text: &str) {
    h.event(Event::Text(text.to_owned()));
    h.run_steps(3);
}

#[test]
fn what_is_written_is_searched_and_the_keys_go_through_the_matches() {
    let (mut h, seen, find) = harness();
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(seen.borrow().is_empty(), "nothing to go through yet");
    write(&mut h, "río");
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(find.borrow().text(), "río");
    assert_eq!(
        *seen.borrow(),
        [
            Outcome::Search("río".to_owned()),
            Outcome::Next,
            Outcome::Previous,
            Outcome::Close
        ]
    );
}

#[test]
fn asking_again_selects_what_was_there_so_that_writing_replaces_it() {
    let (mut h, seen, find) = harness();
    h.run_steps(3);
    write(&mut h, "uno");
    find.borrow_mut().open();
    h.run_steps(3);
    write(&mut h, "dos");
    assert_eq!(find.borrow().text(), "dos");
    assert_eq!(
        seen.borrow().last(),
        Some(&Outcome::Search("dos".to_owned()))
    );
}

#[test]
fn the_buttons_move_clear_and_close() {
    let (mut h, seen, find) = harness();
    h.run_steps(3);
    write(&mut h, "a");
    for name in [
        "Anterior (Mayús+Intro)",
        "Siguiente (Intro)",
        "Borrar",
        "Cerrar (Esc)",
    ] {
        h.get_by_label(name).click();
        h.run_steps(3);
    }
    assert_eq!(find.borrow().text(), "");
    assert_eq!(
        seen.borrow()[1..],
        [
            Outcome::Previous,
            Outcome::Next,
            Outcome::Search(String::new()),
            Outcome::Close
        ]
    );
}

#[test]
fn the_count_says_how_it_went() {
    let (mut h, _, find) = harness();
    find.borrow_mut().found(Some((0, 1000)));
    h.run_steps(3);
    h.get_by_label("Sin resultados");
    find.borrow_mut().found(Some((1000, 1000)));
    h.run_steps(3);
    h.get_by_label("más de 1000");
    assert_eq!(counted(1, 1000), "1 resultado");
    assert_eq!(counted(7, 1000), "7 resultados");
}

#[test]
fn the_right_button_on_the_field_asks_for_its_menu() {
    let (mut h, seen, _) = harness();
    h.run_steps(3);
    let at = h.get_by_label("Buscar en la página").rect().center();
    h.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    assert!(matches!(seen.borrow()[..], [Outcome::Menu(_)]), "{seen:?}");
}

#[test]
fn the_button_under_the_pointer_is_said() {
    let (mut h, _, find) = harness();
    h.run_steps(3);
    assert!(find.borrow().tip().is_none());
    h.get_by_label("Siguiente (Intro)").hover();
    h.run_steps(3);
    let said = find.borrow().tip().map(|t| t.text.clone());
    assert_eq!(said.as_deref(), Some("Siguiente (Intro)"));
}

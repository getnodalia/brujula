// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use egui::Key;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

/// A view of `size` with the browser's fonts and look.
fn harness(size: Vec2, mut draw: impl FnMut(&mut Ui, &Look) + 'static) -> Harness<'static> {
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    Harness::builder().with_size(size).build_ui(move |view| {
        if !ready {
            view.ctx().set_fonts(fonts.clone());
            look.apply(view.ctx());
            ready = true;
            view.ctx().request_repaint();
            return;
        }
        draw(view, &look);
    })
}

#[test]
fn the_header_says_the_title_and_its_buttons_answer() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let long = "Una página con un título tan largo que no cabe de ninguna manera en la tarjeta";
    let mut h = harness(vec2(420.0, HEIGHT), move |ui, look| {
        let mut tip = None;
        if let Some(outcome) = header(ui, look, long, "Abrir en pestaña", &mut tip) {
            shown.borrow_mut().push(outcome);
        }
    });
    h.run_steps(3);
    h.get_by_label(long);
    h.get_by_label("Abrir en pestaña").click();
    h.run_steps(3);
    h.get_by_label("Cerrar (Esc)").click();
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Keep, Outcome::Close]);
    // The buttons keep their room: the title gives way.
    let tab = h.get_by_label("Abrir en pestaña").rect();
    assert!(h.get_by_label(long).rect().right() <= tab.left());
}

#[test]
fn the_header_is_used_with_the_keyboard_too() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let mut h = harness(vec2(420.0, HEIGHT), move |ui, look| {
        let mut tip = None;
        if let Some(outcome) = header(ui, look, "Título", "Abrir en Brújula", &mut tip) {
            shown.borrow_mut().push(outcome);
        }
    });
    h.run_steps(3);
    h.key_press(Key::Tab);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.key_press(Key::Tab);
    h.run_steps(3);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Keep, Outcome::Close]);
}

#[test]
fn the_note_brings_the_tab_back() {
    let pressed = Rc::new(Cell::new(0));
    let count = pressed.clone();
    let mut h = harness(NOTE, move |ui, look| {
        if note(
            ui,
            look,
            "Esta pestaña está en una ventana flotante.",
            "Devolverla a esta ventana",
        ) {
            count.set(count.get() + 1);
        }
    });
    h.run_steps(3);
    h.get_by_label("Esta pestaña está en una ventana flotante.");
    h.get_by_label("Devolverla a esta ventana").click();
    h.run_steps(3);
    assert_eq!(pressed.get(), 1);
}

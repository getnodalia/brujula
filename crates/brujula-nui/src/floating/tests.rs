// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Modifiers, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn harness(model: Model) -> (Harness<'static>, Rc<RefCell<Vec<Outcome>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(vec2(800.0, HEIGHT))
        .with_step_dt(1.0 / 60.0)
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            if let Some(outcome) = ui(view, &look, &model) {
                shown.borrow_mut().push(outcome);
            }
        });
    (h, seen)
}

fn model() -> Model {
    Model {
        title: "Rutas de senderismo – Brújula".to_owned(),
        ..Model::default()
    }
}

#[test]
fn every_button_says_what_it_does() {
    let (mut h, seen) = harness(Model {
        page: Some(Switch {
            on: false,
            icon: "plus",
            tip: "Instalar la app".to_owned(),
        }),
        ..model()
    });
    h.run_steps(3);
    for name in [
        "Barra lateral (Ctrl+B)",
        "Instalar la app",
        "Minimizar",
        "Maximizar",
        "Cerrar",
    ] {
        h.get_by_label(name).click();
        h.run_steps(2);
    }
    assert_eq!(
        *seen.borrow(),
        vec![
            Outcome::ToggleSidebar,
            Outcome::PageAction,
            Outcome::Minimize,
            Outcome::Maximize,
            Outcome::Close
        ]
    );
}

#[test]
fn a_maximized_window_offers_to_restore_it_and_no_page_button_is_made_up() {
    let (mut h, _) = harness(Model {
        maximized: true,
        ..model()
    });
    h.run_steps(3);
    assert!(h.query_by_label("Restaurar").is_some());
    assert!(h.query_by_label("Maximizar").is_none());
    assert!(h.query_by_label("Instalar la app").is_none());
}

fn press(h: &mut Harness<'_>, at: Pos2, button: PointerButton, pressed: bool) {
    h.event(Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

#[test]
fn the_empty_bar_is_a_title_bar_and_a_button_is_not() {
    let (mut h, seen) = harness(model());
    h.run_steps(3);
    let empty = pos2(200.0, HEIGHT / 2.0);
    let close = h.get_by_label("Cerrar").rect().center();
    // A press on a button that moves off it moves nothing.
    for (from, to) in [
        (close, close - vec2(60.0, 0.0)),
        (empty, empty + vec2(40.0, 0.0)),
    ] {
        h.event(Event::PointerMoved(from));
        press(&mut h, from, PointerButton::Primary, true);
        h.run_steps(1);
        h.event(Event::PointerMoved(to));
        h.run_steps(1);
        press(&mut h, to, PointerButton::Primary, false);
        h.run_steps(60);
    }
    assert_eq!(*seen.borrow(), vec![Outcome::MoveWindow]);
    seen.borrow_mut().clear();
    h.event(Event::PointerMoved(empty));
    for _ in 0..2 {
        for pressed in [true, false] {
            press(&mut h, empty, PointerButton::Primary, pressed);
            h.run_steps(1);
        }
    }
    h.run_steps(60);
    for button in [PointerButton::Middle, PointerButton::Secondary] {
        for pressed in [true, false] {
            press(&mut h, empty, button, pressed);
            h.run_steps(1);
        }
        h.run_steps(60);
    }
    assert_eq!(
        *seen.borrow(),
        vec![
            Outcome::TitleDoubleClick,
            Outcome::TitleMiddleClick,
            Outcome::TitleRightClick
        ]
    );
}

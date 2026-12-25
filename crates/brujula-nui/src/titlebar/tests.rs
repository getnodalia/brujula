// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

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
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            let mut tip = None;
            if let Some(outcome) = ui(view, &look, &model, &mut tip) {
                shown.borrow_mut().push(outcome);
            }
        });
    (h, seen)
}

fn press(h: &mut Harness<'static>, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(3);
}

#[test]
fn every_button_says_what_it_does() {
    let (mut h, seen) = harness(Model {
        title: "Correo".to_owned(),
        back: true,
        forward: true,
        ..Model::default()
    });
    h.run_steps(3);
    for name in [
        "Atrás (Alt+←)",
        "Adelante (Alt+→)",
        "Recargar (Ctrl+R)",
        "Minimizar",
        "Maximizar",
        "Cerrar",
    ] {
        press(&mut h, name);
    }
    use floating::Outcome::{Close, Maximize, Minimize};
    assert_eq!(
        *seen.borrow(),
        [
            Outcome::Back,
            Outcome::Forward,
            Outcome::Reload,
            Outcome::Window(Minimize),
            Outcome::Window(Maximize),
            Outcome::Window(Close),
        ]
    );
}

#[test]
fn with_nowhere_to_go_the_arrows_do_nothing_and_loading_offers_to_stop() {
    let (mut h, seen) = harness(Model {
        loading: true,
        maximized: true,
        ..Model::default()
    });
    h.run_steps(3);
    press(&mut h, "Atrás (Alt+←)");
    press(&mut h, "Adelante (Alt+→)");
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    press(&mut h, "Detener (Ctrl+R)");
    assert_eq!(*seen.borrow(), [Outcome::Reload]);
    h.get_by_label("Restaurar");
}

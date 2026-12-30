// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn look() -> Look {
    Look::new(false, "#0c9a58", false)
}

/// A view of `size` with the browser's fonts and look.
fn harness(size: Vec2, mut draw: impl FnMut(&mut Ui, &Look) + 'static) -> Harness<'static> {
    let look = look();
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

fn notice(text: &str, actions: &[(&str, bool)]) -> Notice {
    Notice {
        icon: "ndl-check-symbolic".to_owned(),
        text: text.to_owned(),
        actions: actions
            .iter()
            .map(|(label, main)| ((*label).to_owned(), *main))
            .collect(),
    }
}

#[test]
fn a_notice_is_as_wide_as_it_needs_and_wraps_what_does_not_fit() {
    let (ruler, look) = (Ruler::new(), look());
    let short = notice("Enlace copiado", &[]).size(&ruler, &look, 640.0);
    assert!(short.x < 200.0, "{short:?}");
    assert_eq!(short.y, BUTTON);
    let long = notice(&"Una frase larga. ".repeat(12), &[("Deshacer", true)]);
    let wide = long.size(&ruler, &look, 640.0);
    assert!(wide.y > BUTTON, "{wide:?}");
    // A narrow window makes it taller, not wider than the room.
    let narrow = long.size(&ruler, &look, 320.0);
    assert!(narrow.x <= 320.0, "{narrow:?}");
    assert!(narrow.y > wide.y, "{narrow:?} {wide:?}");
}

#[test]
fn the_buttons_of_a_notice_answer_with_their_place() {
    let notice = notice(
        "Esta web pide otro navegador.",
        &[("Instalar y ver aquí", true), ("Abrir en Chrome", false)],
    );
    let size = notice.size(&Ruler::new(), &look(), 640.0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let mut h = harness(size, move |ui, look| {
        let mut tip = None;
        if let Some(outcome) = notice.ui(ui, look, &mut tip) {
            shown.borrow_mut().push(outcome);
        }
    });
    h.run_steps(3);
    h.get_by_label("Esta web pide otro navegador.");
    for name in ["Abrir en Chrome", "Instalar y ver aquí", "Cerrar"] {
        h.get_by_label(name).click();
        h.run_steps(3);
    }
    assert_eq!(
        *seen.borrow(),
        [Outcome::Action(1), Outcome::Action(0), Outcome::Close]
    );
    let first = h.get_by_label("Instalar y ver aquí").rect();
    assert!(first.right() <= h.get_by_label("Abrir en Chrome").rect().left());
}

#[test]
fn the_player_offers_its_buttons_only_once_it_has_failed() {
    let starting = State {
        text: "Preparando el reproductor…".to_owned(),
        busy: true,
    };
    let failed = State {
        text: "No se pudo mostrar la página: no arranca".to_owned(),
        busy: false,
    };
    let size = starting.size(&Ruler::new(), &look(), 800.0);
    let mut h = harness(size, move |ui, look| {
        assert_eq!(starting.ui(ui, look), None);
    });
    h.run_steps(3);
    h.get_by_label("Preparando el reproductor…");
    assert!(h.query_by_label(RETRY).is_none());

    let size = failed.size(&Ruler::new(), &look(), 800.0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let mut h = harness(size, move |ui, look| {
        if let Some(choice) = failed.ui(ui, look) {
            shown.borrow_mut().push(choice);
        }
    });
    h.run_steps(3);
    h.get_by_label(RETRY).click();
    h.run_steps(3);
    h.get_by_label(LEAVE).click();
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Choice::Retry, Choice::Leave]);
}

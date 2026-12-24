// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

struct Seen {
    library: Library,
    model: Model,
    outcomes: Vec<Outcome>,
}

fn entry(title: &str, face: Face) -> Row {
    Row::Entry(Entry {
        title: title.to_owned(),
        detail: "detalle".to_owned(),
        tip: format!("/ruta/{title}"),
        face,
    })
}

fn pages() -> Model {
    Model {
        section: Section::History,
        rows: Rc::new(vec![
            Row::Day("Hoy".to_owned()),
            entry("Sierra", Face::Globe),
            entry("Costa", Face::Globe),
        ]),
        empty: "No hay nada en el historial.",
        every_row: false,
    }
}

fn harness(model: Model) -> (Harness<'static>, Rc<RefCell<Seen>>) {
    let mut library = Library::default();
    library.open("", false);
    let seen = Rc::new(RefCell::new(Seen {
        library,
        model,
        outcomes: Vec::new(),
    }));
    let shown = seen.clone();
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(vec2(220.0, 400.0))
        .build_ui(move |ui| {
            if !ready {
                ui.ctx().set_fonts(fonts.clone());
                look.apply(ui.ctx());
                ready = true;
                ui.ctx().request_repaint();
                return;
            }
            let seen = &mut *shown.borrow_mut();
            let area = ui.max_rect();
            if let Some(outcome) = seen.library.ui(ui, &look, area, &seen.model) {
                seen.outcomes.push(outcome);
            }
        });
    (h, seen)
}

fn wheel(h: &mut Harness<'static>) {
    h.event(Event::PointerMoved(pos2(100.0, 250.0)));
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -600.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    h.run_steps(8);
}

#[test]
fn a_page_of_the_history_is_chosen_by_its_place_in_the_rows() {
    let (mut h, seen) = harness(pages());
    h.run_steps(3);
    assert!(h.query_by_label("Sierra, detalle").is_some());
    h.get_by_label("Costa, detalle").click();
    h.run_steps(2);
    // The heading of the day is a row too.
    assert_eq!(seen.borrow().outcomes, vec![Outcome::Open(2)]);
}

#[test]
fn the_search_takes_the_keyboard_and_says_what_is_typed() {
    let (mut h, seen) = harness(pages());
    h.run_steps(3);
    h.event(Event::Text("sie".to_owned()));
    h.run_steps(2);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Search("sie".to_owned()))
    );
    // Escape empties it, and a second one gives the keyboard back.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Search(String::new()))
    );
    // The field still has the keyboard.
    h.event(Event::Text("co".to_owned()));
    h.run_steps(2);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Search("co".to_owned()))
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(seen.borrow().outcomes.last(), Some(&Outcome::Leave));
}

#[test]
fn it_opens_at_the_top_again() {
    let rows = (0..200)
        .map(|i| entry(&format!("Página {i}"), Face::Globe))
        .collect();
    let (mut h, seen) = harness(Model {
        rows: Rc::new(rows),
        ..pages()
    });
    h.run_steps(3);
    let first = h.get_by_label("Página 0, detalle").rect().top();
    wheel(&mut h);
    assert!(h.get_by_label("Página 0, detalle").rect().top() < first - 100.0);
    seen.borrow_mut().library.open("", false);
    h.run_steps(3);
    assert_eq!(h.get_by_label("Página 0, detalle").rect().top(), first);
}

#[test]
fn the_cross_empties_the_search() {
    let (mut h, seen) = harness(pages());
    h.run_steps(3);
    assert!(h.query_by_label("Borrar la búsqueda").is_none());
    h.event(Event::Text("x".to_owned()));
    h.run_steps(2);
    h.get_by_label("Borrar la búsqueda").click();
    h.run_steps(3);
    assert_eq!(
        seen.borrow().outcomes.last(),
        Some(&Outcome::Search(String::new()))
    );
    assert!(h.query_by_label("Borrar la búsqueda").is_none());
}

#[test]
fn the_back_button_and_the_sections() {
    let (mut h, seen) = harness(pages());
    h.run_steps(3);
    // The one on show says nothing.
    h.get_by_label("Historial").click();
    h.run_steps(2);
    for name in ["Descargas", "Capturas", "Archivo", "Volver a las pestañas"] {
        h.get_by_label(name).click();
        h.run_steps(2);
    }
    assert_eq!(
        seen.borrow().outcomes,
        vec![
            Outcome::Show(Section::Downloads),
            Outcome::Show(Section::Captures),
            Outcome::Show(Section::Archive),
            Outcome::Back,
        ]
    );
}

#[test]
fn only_the_history_has_a_search_and_an_empty_section_says_so() {
    let (mut h, _) = harness(Model {
        section: Section::Downloads,
        empty: "No hay descargas en la carpeta Descargas.",
        ..Model::default()
    });
    h.run_steps(3);
    assert!(h.query_by_label(SEARCH).is_none());
    assert!(h
        .query_by_label("No hay descargas en la carpeta Descargas.")
        .is_some());
}

#[test]
fn a_long_list_scrolls_and_every_row_can_be_reached() {
    let rows = (0..200)
        .map(|i| entry(&format!("Página {i}"), Face::Globe))
        .collect();
    let (mut h, seen) = harness(Model {
        rows: Rc::new(rows),
        ..pages()
    });
    h.run_steps(3);
    let first = h.get_by_label("Página 0, detalle").rect().top();
    wheel(&mut h);
    assert!(h.get_by_label("Página 0, detalle").rect().top() < first - 100.0);
    assert!(seen.borrow().outcomes.is_empty());
}

#[test]
fn a_long_name_keeps_both_its_ends() {
    let name = "captura-de-una-pagina-con-un-nombre-muy-largo-2026-12-24-09-30.png";
    let fonts = crate::look::fonts();
    let mut ready = false;
    let cut = Rc::new(RefCell::new(String::new()));
    let out = cut.clone();
    let mut h = Harness::new_ui(move |ui| {
        if !ready {
            ui.ctx().set_fonts(fonts.clone());
            ready = true;
            ui.ctx().request_repaint();
            return;
        }
        let font = FontId::proportional(13.0);
        *out.borrow_mut() = middle(ui, name, &font, 160.0);
        assert_eq!(middle(ui, "a.png", &font, 160.0), "a.png");
    });
    h.run_steps(3);
    let cut = cut.borrow();
    let (start, end) = cut.split_once('…').expect("cut in the middle");
    assert!(name.starts_with(start) && name.ends_with(end), "{cut}");
    assert!(end.ends_with(".png"), "{cut}");
}

#[test]
fn it_slides_in_from_the_side_unless_less_movement_is_wanted() {
    let shift = |still| {
        let out = Rc::new(RefCell::new(Vec::new()));
        let seen = out.clone();
        let look = Look::new(false, "", still);
        let mut library = Library::default();
        library.open("", true);
        let mut h = Harness::builder()
            .with_step_dt(1.0 / 60.0)
            .build_ui(move |ui| {
                seen.borrow_mut().push(library.shift(ui, &look, 200.0));
            });
        h.run_steps(30);
        let shifts = out.borrow().clone();
        shifts
    };
    let moving = shift(false);
    assert!(moving.first().is_some_and(|x| *x > 150.0), "{moving:?}");
    assert!(moving.windows(2).all(|w| w[1] <= w[0]), "{moving:?}");
    assert_eq!(moving.last(), Some(&0.0));
    assert!(shift(true).iter().all(|x| *x == 0.0));
}

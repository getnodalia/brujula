// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;
use crate::sidebar::{Face, Outcome as Do};
use crate::top::{Mark, Switch};

fn tab(id: u64, title: &str) -> Tab {
    Tab {
        id,
        title: title.to_owned(),
        icon: "globe".to_owned(),
        ..Tab::default()
    }
}

fn sample() -> Model {
    let switch = |on, icon, tip: &str| {
        Some(Switch {
            on,
            icon,
            tip: tip.to_owned(),
        })
    };
    let mut pinned = tab(1, "Correo");
    pinned.pinned = true;
    let mut current = tab(2, "Rutas");
    current.current = true;
    let mut noisy = tab(3, "Radio");
    noisy.sound = Sound::Playing;
    Model {
        top: Top {
            back: true,
            address: "rutas.example".to_owned(),
            mark: Mark::Unsafe,
            extensions: true,
            page: switch(true, "window", "Instalar la app"),
            shield: switch(true, "shield-check", "Bloqueador activo"),
            star: switch(false, "star", "Añadir a marcadores"),
            ..Top::default()
        },
        tabs: vec![pinned, current, noisy],
        assistant: true,
        maximized: false,
    }
}

struct Seen {
    view: TabBar,
    outcomes: Vec<Outcome>,
}

fn harness(model: Model, width: f32) -> (Harness<'static>, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen {
        view: TabBar::new(),
        outcomes: Vec::new(),
    }));
    let theirs = seen.clone();
    let look = Look::new(false, "#0c9a58", true);
    let mut ready = false;
    let h = Harness::builder()
        .with_size(vec2(width, HEIGHT))
        .with_step_dt(1.0 / 60.0)
        .build_ui(move |ui| {
            if !ready {
                ui.ctx().set_fonts(crate::look::fonts());
                look.apply(ui.ctx());
                ready = true;
                ui.ctx().request_repaint();
                return;
            }
            let mut seen = theirs.borrow_mut();
            if let Some(outcome) = seen.view.ui(ui, &look, &model) {
                seen.outcomes.push(outcome);
            }
        });
    (h, seen)
}

fn click(h: &mut Harness<'_>, at: Pos2, button: PointerButton) {
    h.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn press(h: &mut Harness<'_>, label: &str, button: PointerButton) {
    let at = h.get_by_label(label).rect().center();
    click(h, at, button);
}

fn last(seen: &Rc<RefCell<Seen>>) -> Option<Outcome> {
    seen.borrow().outcomes.last().cloned()
}

#[test]
fn every_button_of_the_bar_does_its_own_thing() {
    let (mut h, seen) = harness(sample(), 1000.0);
    h.run_steps(3);
    for (label, outcome) in [
        ("Atrás (Alt+←)", Outcome::Do(Do::Back)),
        ("Recargar (Ctrl+R)", Outcome::Do(Do::Reload)),
        (
            "Dirección sin cifrar: rutas.example",
            Outcome::Do(Do::Address),
        ),
        ("Instalar la app", Outcome::Do(Do::PageAction)),
        ("Añadir a marcadores", Outcome::Do(Do::Star)),
        ("Bloqueador activo", Outcome::Do(Do::Shield)),
        ("Asistente de IA (Ctrl+Mayús+A)", Outcome::Do(Do::Assistant)),
        ("Minimizar", Outcome::Minimize),
        ("Maximizar", Outcome::Maximize),
        ("Cerrar", Outcome::CloseWindow),
        ("Nueva pestaña (Ctrl+T)", Outcome::Do(Do::NewTab)),
    ] {
        press(&mut h, label, PointerButton::Primary);
        assert_eq!(last(&seen), Some(outcome), "{label}");
    }
}

#[test]
fn what_opens_under_a_button_says_where_the_button_is() {
    let (mut h, seen) = harness(sample(), 1000.0);
    h.run_steps(3);
    press(&mut h, "Menú", PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Do(Do::Menu(_)))));
    press(&mut h, "Extensiones", PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Do(Do::Extensions(_)))));
    press(&mut h, "Biblioteca (Ctrl+H)", PointerButton::Primary);
    let Some(Outcome::Library(at)) = last(&seen) else {
        panic!("{:?}", last(&seen));
    };
    // The same button the keyboard shortcut opens it under.
    assert_eq!(seen.borrow().view.library_rect(), Some(at));
    press(&mut h, "Descargas", PointerButton::Primary);
    let Some(Outcome::Do(Do::Downloads(at))) = last(&seen) else {
        panic!("{:?}", last(&seen));
    };
    assert_eq!(seen.borrow().view.downloads_rect(), Some(at));
}

#[test]
fn what_cannot_be_done_is_not_offered() {
    let (mut h, seen) = harness(
        Model {
            top: Top::default(),
            ..Model::default()
        },
        1000.0,
    );
    h.run_steps(3);
    for absent in ["Extensiones", "Asistente de IA (Ctrl+Mayús+A)"] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    // Back with nowhere to go back to.
    press(&mut h, "Atrás (Alt+←)", PointerButton::Primary);
    assert_eq!(last(&seen), None);
}

#[test]
fn a_tab_is_selected_closed_silenced_or_given_its_menu() {
    let (mut h, seen) = harness(sample(), 1000.0);
    h.run_steps(3);
    press(&mut h, "Radio", PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::Select(3))));
    press(&mut h, "Radio", PointerButton::Middle);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::Close(3))));
    press(&mut h, "Radio", PointerButton::Secondary);
    assert!(matches!(last(&seen), Some(Outcome::Do(Do::TabMenu(3, _)))));
    press(&mut h, "Cerrar Rutas", PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::Close(2))));
    press(&mut h, "Silenciar la pestaña", PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::Mute(3))));
    // A pinned tab is its icon: nothing to close it with.
    assert!(h.query_by_label("Cerrar Correo").is_none());
    press(&mut h, "Correo, anclada", PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::Select(1))));
}

#[test]
fn many_tabs_stop_shrinking_and_the_one_in_front_is_brought_into_view() {
    let mut model = sample();
    model.tabs = (1..=30).map(|i| tab(i, &format!("Pestaña {i}"))).collect();
    model.tabs[27].current = true;
    let (mut h, _) = harness(model, 1000.0);
    h.run_steps(8);
    let current = h.get_by_label("Pestaña 28").rect();
    assert!((current.width() - NARROWEST).abs() < 1.0, "{current:?}");
    assert!(
        current.left() >= 0.0 && current.right() <= 1000.0,
        "{current:?}"
    );
}

#[test]
fn the_empty_bar_is_the_title_bar_of_the_window() {
    let (mut h, seen) = harness(sample(), 1000.0);
    h.run_steps(3);
    // Above the field, where there is no button.
    let empty = pos2(300.0, 4.0);
    click(&mut h, empty, PointerButton::Secondary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::TitleRightClick)));
    click(&mut h, empty, PointerButton::Primary);
    click(&mut h, empty, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::TitleDoubleClick)));
    h.event(Event::PointerMoved(empty));
    h.event(Event::PointerButton {
        pos: empty,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerMoved(empty + vec2(40.0, 0.0)));
    h.run_steps(2);
    assert_eq!(last(&seen), Some(Outcome::Do(Do::MoveWindow)));
}

#[test]
fn what_is_under_the_pointer_in_the_row_of_tabs_is_named() {
    let (mut h, seen) = harness(sample(), 1000.0);
    h.run_steps(3);
    for (label, tip) in [
        ("Radio", "Radio"),
        ("Cerrar Rutas", "Cerrar pestaña"),
        ("Nueva pestaña (Ctrl+T)", "Nueva pestaña (Ctrl+T)"),
    ] {
        let at = h.get_by_label(label).rect().center();
        h.event(Event::PointerMoved(at));
        h.run_steps(2);
        let shown = seen.borrow().view.tip().cloned().expect(label);
        assert_eq!(shown.text, tip);
        assert!(shown.at.contains(at), "{label}: {shown:?}");
    }
    h.event(Event::PointerMoved(pos2(300.0, 4.0)));
    h.run_steps(2);
    assert_eq!(seen.borrow().view.tip(), None);
}

#[test]
fn left_alone_the_bar_stops_asking_for_frames() {
    let (mut h, _) = harness(sample(), 1000.0);
    assert!(h.run() < 20);
}

fn essentials() -> Vec<Essential> {
    (1..=3)
        .map(|id| Essential {
            id,
            name: format!("Sitio {id}"),
            face: Face::Letter("S".to_owned(), Color32::DARK_GRAY),
            current: false,
            open: false,
        })
        .collect()
}

#[derive(Default)]
struct Column {
    view: Rail,
    outcomes: Vec<Do>,
}

fn column() -> (Harness<'static>, Rc<RefCell<Column>>) {
    let seen: Rc<RefCell<Column>> = Rc::default();
    let theirs = seen.clone();
    let look = Look::new(false, "#0c9a58", true);
    let list = essentials();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(rail_size(list.len()))
        .with_step_dt(1.0 / 60.0)
        .build_ui(move |ui| {
            if !ready {
                ui.ctx().set_fonts(crate::look::fonts());
                look.apply(ui.ctx());
                ready = true;
                ui.ctx().request_repaint();
                return;
            }
            let mut seen = theirs.borrow_mut();
            if let Some(outcome) = seen.view.ui(ui, &look, &list) {
                seen.outcomes.push(outcome);
            }
        });
    (h, seen)
}

#[test]
fn a_tile_of_the_column_opens_has_a_menu_and_is_named() {
    let (mut h, seen) = column();
    h.run_steps(3);
    let at = h.get_by_label("Sitio 2").rect().center();
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    assert_eq!(
        seen.borrow().view.tip().map(|t| t.text.as_str()),
        Some("Sitio 2")
    );
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(seen.borrow().outcomes.last(), Some(&Do::OpenEssential(2)));
    click(&mut h, at, PointerButton::Secondary);
    assert!(matches!(
        seen.borrow().outcomes.last(),
        Some(Do::EssentialMenu(2, _))
    ));
}

#[test]
fn a_tile_of_the_column_dragged_down_lands_after_the_other() {
    let (mut h, seen) = column();
    h.run_steps(3);
    let from = h.get_by_label("Sitio 1").rect().center();
    let to = h.get_by_label("Sitio 3").rect().center() + vec2(0.0, 6.0);
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    for part in [0.5, 1.0] {
        h.event(Event::PointerMoved(from + (to - from) * part));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: to,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
    assert_eq!(
        seen.borrow().outcomes,
        [Do::MoveEssential {
            id: 1,
            onto: 3,
            after: true
        }]
    );
}

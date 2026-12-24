// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;
use crate::bottom::{self, Bottom, Space};
use crate::top::{Mark, Switch, Top};

struct Seen {
    model: Model,
    outcomes: Vec<Outcome>,
}

fn tab(id: u64, title: &str) -> Tab {
    Tab {
        id,
        title: title.to_owned(),
        icon: "globe".to_owned(),
        ..Tab::default()
    }
}

fn top_sample() -> Top {
    let switch = |on, icon, tip: &str| {
        Some(Switch {
            on,
            icon,
            tip: tip.to_owned(),
        })
    };
    Top {
        back: true,
        address: "rutas.example".to_owned(),
        mark: Mark::Unsafe,
        sidebar: true,
        shield: switch(true, "shield-check", "Bloqueador activo"),
        star: switch(false, "star", "Añadir a marcadores"),
        ..Top::default()
    }
}

fn bottom_sample() -> Bottom {
    let space = |id, name: &str, current| Space {
        id,
        name: name.to_owned(),
        icon: "home".to_owned(),
        current,
    };
    Bottom {
        spaces: vec![space(1, "Casa", true), space(2, "Trabajo", false)],
        ..Bottom::default()
    }
}

fn sample() -> Model {
    let essential = |id, name: &str| Essential {
        id,
        name: name.to_owned(),
        face: Face::Letter(name[..1].to_owned(), Color32::DARK_GRAY),
        current: false,
        open: false,
    };
    let mut current = tab(2, "Rutas");
    current.current = true;
    let mut pinned = tab(1, "Correo");
    pinned.pinned = true;
    pinned.away = true;
    let mut noisy = tab(3, "Radio");
    noisy.sound = Sound::Playing;
    Model {
        top: top_sample(),
        bottom: bottom_sample(),
        essentials: vec![essential(1, "Uno"), essential(2, "Dos")],
        entries: vec![
            Entry::Tab(pinned),
            Entry::Folder(Folder {
                id: 7,
                name: "Viajes".to_owned(),
                open: true,
                smart: false,
                count: 1,
                depth: 0,
                tip: "Viajes (carpeta)".to_owned(),
            }),
            Entry::Tab(current),
            Entry::Tab(noisy),
        ],
        library: None,
        every_row: false,
    }
}

fn harness(model: Model) -> (Harness<'static>, Rc<RefCell<Seen>>) {
    harness_at(model, 0.25)
}

/// A harness where each frame takes `step` seconds.
fn harness_at(model: Model, step: f32) -> (Harness<'static>, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen {
        model,
        outcomes: Vec::new(),
    }));
    let theirs = seen.clone();
    let look = Look::new(false, "#0c9a58", true);
    let mut view = Sidebar::new();
    let mut ready = false;
    let harness = Harness::builder()
        .with_size(vec2(220.0, 500.0))
        .with_step_dt(step)
        .build_ui(move |ui| {
            if !ready {
                ui.ctx().set_fonts(crate::look::fonts());
                look.apply(ui.ctx());
                ready = true;
                ui.ctx().request_repaint();
                return;
            }
            let outcome = view.ui(ui, &look, &theirs.borrow().model);
            if let Some(outcome) = outcome {
                theirs.borrow_mut().outcomes.push(outcome);
            }
        });
    (harness, seen)
}

fn center(h: &Harness<'_>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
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

fn drag(h: &mut Harness<'_>, from: Pos2, to: Pos2) {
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
}

fn last(seen: &Rc<RefCell<Seen>>) -> Option<Outcome> {
    seen.borrow().outcomes.last().cloned()
}

#[test]
fn a_click_selects_a_tab_and_the_other_buttons_close_or_open_its_menu() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    let at = center(&h, "Radio, con sonido");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Select(3)));
    click(&mut h, at, PointerButton::Middle);
    assert_eq!(last(&seen), Some(Outcome::Close(3)));
    click(&mut h, at, PointerButton::Secondary);
    assert!(matches!(last(&seen), Some(Outcome::TabMenu(3, _))));
}

#[test]
fn the_buttons_of_a_row_do_their_own_thing() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    for (label, outcome) in [
        ("Cerrar Rutas", Outcome::Close(2)),
        ("Silenciar la pestaña", Outcome::Mute(3)),
        ("Volver a la página anclada", Outcome::Home(1)),
        ("Nueva pestaña", Outcome::NewTab),
    ] {
        let at = center(&h, label);
        click(&mut h, at, PointerButton::Primary);
        assert_eq!(last(&seen), Some(outcome), "{label}");
    }
    let at = center(&h, "Nueva carpeta");
    click(&mut h, at, PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::NewFolder(_))));
}

#[test]
fn a_pinned_tab_has_no_close_button() {
    let (mut h, _) = harness(sample());
    h.run_steps(3);
    assert!(h.query_by_label("Cerrar Correo").is_none());
    assert!(h.query_by_label("Cerrar Radio").is_some());
}

#[test]
fn folders_fold_and_essentials_open() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    let at = center(&h, "Carpeta Viajes, abierta, 1 pestañas");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Fold(7)));
    click(&mut h, at, PointerButton::Secondary);
    assert!(matches!(last(&seen), Some(Outcome::FolderMenu(7, _))));
    let at = center(&h, "Dos");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::OpenEssential(2)));
}

#[test]
fn a_tab_dragged_onto_another_moves_before_or_after_it() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    let from = center(&h, "Radio, con sonido");
    let onto = center(&h, "Rutas");
    drag(&mut h, from, onto - vec2(0.0, 8.0));
    assert_eq!(
        seen.borrow().outcomes,
        vec![Outcome::Move {
            tab: 3,
            onto: 2,
            after: false
        }]
    );
    seen.borrow_mut().outcomes.clear();
    drag(&mut h, from, onto + vec2(0.0, 8.0));
    assert_eq!(
        seen.borrow().outcomes,
        vec![Outcome::Move {
            tab: 3,
            onto: 2,
            after: true
        }]
    );
}

#[test]
fn essentials_are_reordered_by_dragging() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    let from = center(&h, "Uno");
    let onto = center(&h, "Dos");
    drag(&mut h, from, onto + vec2(8.0, 0.0));
    assert_eq!(
        seen.borrow().outcomes,
        vec![Outcome::MoveEssential {
            id: 1,
            onto: 2,
            after: true
        }]
    );
}

#[test]
fn the_library_takes_the_place_of_the_list() {
    let mut model = sample();
    model.library = Some(crate::library::Model {
        empty: "No hay nada en el historial.",
        ..Default::default()
    });
    let (mut h, seen) = harness(model);
    h.run_steps(3);
    assert!(h.query_by_label("Rutas").is_none());
    assert!(h.query_by_label("Biblioteca").is_some());
    h.get_by_label("Capturas").click();
    h.run_steps(2);
    assert_eq!(
        seen.borrow().outcomes,
        vec![Outcome::InLibrary(crate::library::Outcome::Show(
            crate::library::Section::Captures
        ))]
    );
    // The buttons of the bar are centred in its 48 points.
    let top = h.get_by_label("Menú").rect().top() - 12.0;
    let tall = h.get_by_label("Nueva pestaña").rect().bottom() - top;
    assert!(tall <= top_height(2) + 0.5, "{tall}");
}

#[test]
fn a_long_list_draws_only_the_rows_in_view_and_shows_the_current_one() {
    let entries = (0..2000)
        .map(|i| {
            let mut t = tab(i, &format!("Pestaña {i}"));
            t.current = i == 1500;
            Entry::Tab(t)
        })
        .collect();
    let (mut h, _) = harness(Model {
        entries,
        ..Model::default()
    });
    h.run_steps(5);
    assert!(h.query_by_label("Pestaña 1500").is_some());
    assert!(h.query_by_label("Pestaña 0").is_none());
    assert!(h.query_by_label("Pestaña 1900").is_none());
}

#[test]
fn left_alone_it_stops_asking_for_frames() {
    let (mut h, _) = harness(sample());
    let steps = h.run();
    assert!(steps < 30, "{steps}");
}

#[test]
fn a_screen_reader_gets_the_rows_that_are_out_of_sight() {
    let mut model = sample();
    model
        .entries
        .extend((100..160).map(|i| Entry::Tab(tab(i, &format!("Tab {i}")))));
    let (mut h, seen) = harness(model);
    h.run_steps(3);
    assert!(h.query_by_label("Tab 159").is_none());
    seen.borrow_mut().model.every_row = true;
    h.run_steps(3);
    assert!(h.query_by_label("Tab 159").is_some());
}

#[test]
fn the_top_moves_through_pages_and_holds_the_address() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    for (label, outcome) in [
        ("Atrás (Alt+←)", Outcome::Back),
        ("Recargar (Ctrl+R)", Outcome::Reload),
        ("Barra lateral (Ctrl+B)", Outcome::ToggleSidebar),
        ("Dirección sin cifrar: rutas.example", Outcome::Address),
        ("Bloqueador activo", Outcome::Shield),
        ("Añadir a marcadores", Outcome::Star),
    ] {
        let at = center(&h, label);
        click(&mut h, at, PointerButton::Primary);
        assert_eq!(last(&seen), Some(outcome), "{label}");
    }
    let at = center(&h, "Menú");
    click(&mut h, at, PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Menu(r)) if r.contains(at)));
    // Nothing to go forward to, nothing to install and no extension.
    let before = seen.borrow().outcomes.len();
    let at = center(&h, "Adelante (Alt+→)");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(seen.borrow().outcomes.len(), before);
    assert!(h.query_by_label("Extensiones").is_none());
}

#[test]
fn the_top_shows_what_the_page_offers() {
    let mut model = sample();
    model.top.extensions = true;
    model.top.loading = true;
    model.top.page = Some(Switch {
        on: false,
        icon: "window",
        tip: "Instalar este sitio".to_owned(),
    });
    let (mut h, seen) = harness(model);
    h.run_steps(3);
    let at = center(&h, "Extensiones");
    click(&mut h, at, PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Extensions(_))));
    for (label, outcome) in [
        ("Detener (Ctrl+R)", Outcome::Reload),
        ("Instalar este sitio", Outcome::PageAction),
    ] {
        let at = center(&h, label);
        click(&mut h, at, PointerButton::Primary);
        assert_eq!(last(&seen), Some(outcome), "{label}");
    }
}

#[test]
fn the_empty_bar_is_the_title_bar_of_the_window() {
    // Frames as short as a screen's, so two clicks are close enough to be a double one.
    let (mut h, seen) = harness_at(sample(), 1.0 / 60.0);
    h.run_steps(3);
    let menu = center(&h, "Menú");
    let side = center(&h, "Barra lateral (Ctrl+B)");
    let empty = pos2((menu.x + 3.0 * 24.0 + side.x) / 2.0, menu.y);
    drag(&mut h, empty, empty + vec2(30.0, 20.0));
    assert_eq!(last(&seen), Some(Outcome::MoveWindow));
    // Long enough after the drag for the next click not to count as its second.
    h.run_steps(60);
    click(&mut h, empty, PointerButton::Primary);
    click(&mut h, empty, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::TitleDoubleClick));
    h.run_steps(60);
    click(&mut h, empty, PointerButton::Secondary);
    assert_eq!(last(&seen), Some(Outcome::TitleRightClick));
    h.run_steps(60);
    click(&mut h, empty, PointerButton::Middle);
    assert_eq!(last(&seen), Some(Outcome::TitleMiddleClick));
    // A drag that starts on a button is not one of the title bar.
    seen.borrow_mut().outcomes.clear();
    drag(&mut h, menu, menu + vec2(30.0, 40.0));
    assert!(seen
        .borrow()
        .outcomes
        .iter()
        .all(|o| *o != Outcome::MoveWindow));
}

#[test]
fn the_bottom_changes_space_and_opens_what_belongs_to_the_window() {
    let (mut h, seen) = harness(sample());
    h.run_steps(3);
    for (label, outcome) in [
        ("Trabajo", Outcome::Space(2)),
        ("Nuevo espacio", Outcome::NewSpace),
        ("Biblioteca (Ctrl+H)", Outcome::Library),
    ] {
        let at = center(&h, label);
        click(&mut h, at, PointerButton::Primary);
        assert_eq!(last(&seen), Some(outcome), "{label}");
    }
    let at = center(&h, "Trabajo");
    click(&mut h, at, PointerButton::Secondary);
    assert!(matches!(last(&seen), Some(Outcome::SpaceMenu(2, r)) if r.contains(at)));
    let at = center(&h, "Descargas");
    click(&mut h, at, PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Downloads(r)) if r.contains(at)));
    let at = center(&h, "Notas de este espacio");
    click(&mut h, at, PointerButton::Primary);
    assert!(matches!(last(&seen), Some(Outcome::Notes(r)) if r.contains(at)));
    assert!(h.query_by_label("Asistente de IA (Ctrl+Mayús+A)").is_none());
}

#[test]
fn a_private_window_with_the_assistant_says_both() {
    let mut model = sample();
    model.bottom.private = true;
    model.bottom.assistant = true;
    let (mut h, seen) = harness(model);
    h.run_steps(3);
    let at = center(&h, "Asistente de IA (Ctrl+Mayús+A)");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Assistant));
    assert!(h
        .query_by_label("Ventana privada: no guarda historial, cookies ni pestañas")
        .is_some());
}

#[test]
fn the_spaces_take_a_row_of_their_own_only_when_they_do_not_fit() {
    let bottom = bottom_sample();
    assert!(bottom::height(200.0, &bottom) > bottom::height(400.0, &bottom));
    // The list ends where the bottom begins.
    let mut model = sample();
    model
        .entries
        .extend((100..160).map(|i| Entry::Tab(tab(i, &format!("Tab {i}")))));
    let (mut h, seen) = harness(model);
    h.run_steps(3);
    // Rows under the bottom are cut off: a press there is for the bottom.
    let at = center(&h, "Casa");
    click(&mut h, at, PointerButton::Primary);
    assert_eq!(last(&seen), Some(Outcome::Space(1)));
}

#[test]
fn every_icon_a_space_can_have_is_drawn() {
    let ctx = egui::Context::default();
    let mut drawn = Vec::new();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        for icon in brujula_core::icons::all() {
            let at = Rect::from_min_size(Pos2::ZERO, vec2(16.0, 16.0));
            let ok = bottom::space_icon(ui.painter(), at, icon.id, Color32::BLACK);
            drawn.push((icon.id, ok));
        }
    });
    out.textures_delta.clear();
    let missing: Vec<_> = drawn
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(id, _)| id)
        .collect();
    assert!(!drawn.is_empty());
    assert!(missing.is_empty(), "{missing:?}");
}

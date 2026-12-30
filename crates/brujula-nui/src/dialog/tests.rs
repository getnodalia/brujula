// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Role;
use egui::{Event, Key};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;

use super::*;

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn look() -> Look {
    Look::new(false, "#0c9a58", false)
}

fn question() -> Dialog {
    Dialog::new(
        "¿Permitir la ubicación?",
        "ejemplo.es quiere saber dónde estás.",
        vec![
            Button::new("No permitir", Kind::Plain),
            Button::new("Permitir", Kind::Suggested),
        ],
        1,
        0,
    )
}

/// The dialog at the size it asks for.
fn harness(mut dialog: Dialog) -> (Harness<'static>, Seen, Rc<RefCell<Dialog>>) {
    let look = look();
    let size = vec2(dialog.width(), dialog.measure(&look));
    let dialog = Rc::new(RefCell::new(dialog));
    let seen = Seen::default();
    let (shown, drawn) = (seen.clone(), dialog.clone());
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder().with_size(size).build_ui(move |view| {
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
    (h, seen, dialog)
}

/// What was answered, leaving out the changes of height.
fn answers(seen: &Seen) -> Vec<Outcome> {
    seen.borrow()
        .iter()
        .filter(|o| !matches!(o, Outcome::Height(_)))
        .cloned()
        .collect()
}

#[test]
fn the_height_measured_before_is_the_one_on_screen() {
    for dialog in [
        question(),
        question().with_input("uno", false, 40),
        question().with_code(21, vec![true; 441], "Esperando al teléfono"),
    ] {
        let (mut h, seen, _) = harness(dialog);
        h.run_steps(4);
        assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    }
}

#[test]
fn a_long_text_scrolls_and_the_buttons_stay() {
    let long = "Una frase que ocupa su sitio.\n".repeat(200);
    let dialog = Dialog::new(
        "Novedades",
        &long,
        vec![Button::new("Cerrar", Kind::Plain)],
        0,
        0,
    );
    let (mut h, seen, _) = harness(dialog);
    h.run_steps(4);
    assert!(h.ctx.content_rect().height() <= MAX_TEXT + BUTTON + SIDE);
    h.get_by_label("Cerrar").click();
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(0)]);
}

#[test]
fn the_heading_and_the_body_are_read_aloud() {
    let (mut h, _, _) = harness(question());
    h.run_steps(3);
    h.get_by_label("¿Permitir la ubicación?");
    h.get_by_label("ejemplo.es quiere saber dónde estás.");
}

#[test]
fn enter_takes_the_default_and_answers_only_once() {
    let (mut h, seen, _) = harness(question());
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(1)]);
}

#[test]
fn escape_cancels_and_tab_reaches_the_other_button() {
    let (mut h, seen, _) = harness(question());
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(0)]);

    let (mut h, seen, _) = harness(question());
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(0)]);
}

#[test]
fn what_is_typed_replaces_what_was_there_and_enter_accepts_it() {
    let (mut h, seen, dialog) = harness(question().with_input("Trabajo", false, 6));
    h.run_steps(3);
    h.event(Event::Text("Viajes largos".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(dialog.borrow().text(), "Viajes");
    assert_eq!(answers(&seen), [Outcome::Answer(1)]);
}

#[test]
fn a_password_is_not_drawn_nor_read_until_asked_for() {
    let (mut h, _, dialog) = harness(question().with_input("", true, 100));
    h.run_steps(3);
    h.event(Event::Text("secreta".to_owned()));
    h.run_steps(3);
    let said = |h: &Harness<'_>| {
        let field = h.get_by_role(Role::PasswordInput);
        field.accesskit_node().value().unwrap_or_default()
    };
    assert!(!said(&h).contains("secreta"));
    h.get_by_label("Mostrar la contraseña").click();
    h.run_steps(3);
    let field = h.get_by_role(Role::TextInput);
    assert_eq!(field.accesskit_node().value().as_deref(), Some("secreta"));
    assert_eq!(dialog.borrow().text(), "secreta");
}

#[test]
fn buttons_that_do_not_fit_side_by_side_are_stacked() {
    let dialog = Dialog::new(
        "Hay dos versiones",
        "",
        vec![
            Button::new("Cancelar", Kind::Plain),
            Button::new("Quedarme con la de este equipo", Kind::Plain),
            Button::new("Quedarme con la de la nube", Kind::Destructive),
        ],
        0,
        0,
    );
    let (mut h, _, _) = harness(dialog);
    h.run_steps(3);
    let cancel = h.get_by_label("Cancelar").rect();
    let cloud = h.get_by_label("Quedarme con la de la nube").rect();
    assert!(cloud.bottom() < cancel.top());
}

#[test]
fn the_shortcuts_are_listed_with_their_keys() {
    let rows = vec![("Buscar en la página".to_owned(), "Ctrl+F".to_owned())];
    let (mut h, _, _) = harness(question().with_list(rows));
    h.run_steps(3);
    h.get_by_label("Buscar en la página: Ctrl+F");
}

#[test]
fn a_switch_is_off_until_pressed() {
    let asked = question()
        .with_field("ana", "Usuario", false)
        .with_check("Recordar contraseña", false);
    let (mut h, _, dialog) = harness(asked);
    h.run_steps(3);
    assert!(!dialog.borrow().checked());
    assert_eq!(dialog.borrow().text(), "ana");
    h.get_by_label("Recordar contraseña").click();
    h.run_steps(3);
    assert!(dialog.borrow().checked());
}

#[test]
fn a_picture_goes_over_the_heading_and_makes_it_taller() {
    let icon = egui::ColorImage::filled([8, 8], egui::Color32::RED);
    let plain = question().measure(&look());
    let tall = question().with_picture(icon.clone()).measure(&look());
    assert!(tall - plain > 72.0, "{plain} {tall}");
    // Measured with one context and drawn with another.
    let (mut h, seen, _) = harness(question().with_picture(icon));
    h.run_steps(3);
    assert!(!seen
        .borrow()
        .iter()
        .any(|o| matches!(o, Outcome::Height(_))));
}

#[test]
fn the_line_under_the_code_can_change() {
    let (mut h, _, dialog) = harness(question().with_code(1, vec![true], "Esperando"));
    h.run_steps(3);
    h.get_by_label("Esperando");
    dialog.borrow_mut().set_note("Conectado");
    h.run_steps(3);
    h.get_by_label("Conectado");
}

#[test]
fn caps_lock_is_told_under_a_password_and_nowhere_else() {
    let said = "Bloqueo de mayúsculas activado";
    let (mut h, seen, dialog) = harness(question().with_input("", true, 100));
    h.run_steps(3);
    assert!(h.query_by_label(said).is_none());
    dialog.borrow_mut().set_caps_lock(true);
    h.run_steps(3);
    h.get_by_label(said);
    assert!(matches!(seen.borrow().last(), Some(Outcome::Height(_))));

    let (mut h, _, dialog) = harness(question().with_input("", false, 100));
    dialog.borrow_mut().set_caps_lock(true);
    h.run_steps(3);
    assert!(h.query_by_label(said).is_none());
}

#[test]
fn the_text_starts_at_the_margin() {
    let (mut h, _, _) = harness(question());
    h.run_steps(3);
    let heading = h.get_by_label("¿Permitir la ubicación?").rect();
    // The harness leaves a margin of its own around the view.
    let margin = h.get_by_label("No permitir").rect().left() - SIDE;
    assert!((heading.top() - margin - TOP).abs() < 1.0, "{heading:?}");
}

#[test]
fn left_alone_it_stops_asking_for_frames() {
    let (mut h, _, _) = harness(question().with_input("", true, 100));
    h.run_steps(80);
    let delay = h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert_eq!(delay, std::time::Duration::MAX);
}

fn master() -> Dialog {
    Dialog::new(
        "Crea la contraseña maestra",
        "Mínimo 8 caracteres.",
        vec![
            Button::new("Cancelar", Kind::Plain),
            Button::new("Aceptar", Kind::Suggested),
        ],
        1,
        0,
    )
    .with_password("Contraseña maestra")
    .with_password("Repítela")
}

#[test]
fn enter_goes_to_the_next_password_and_answers_in_the_last() {
    let (mut h, seen, dialog) = harness(master());
    h.run_steps(3);
    h.event(Event::Text("primera".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(answers(&seen).is_empty());
    h.event(Event::Text("segunda".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(dialog.borrow().text_of(0), "primera");
    assert_eq!(dialog.borrow().text_of(1), "segunda");
    assert_eq!(answers(&seen), [Outcome::Answer(1)]);
}

#[test]
fn a_refused_password_is_emptied_said_and_typed_again() {
    let (mut h, seen, dialog) = harness(master());
    h.run_steps(3);
    h.event(Event::Text("mala".to_owned()));
    h.run_steps(3);
    h.get_by_label("Aceptar").click();
    h.run_steps(3);
    dialog.borrow_mut().refuse("Contraseña incorrecta.", true);
    h.run_steps(3);
    h.get_by_label("Contraseña incorrecta.");
    assert_eq!(dialog.borrow().text(), "");
    h.event(Event::Text("buena".to_owned()));
    h.run_steps(3);
    assert_eq!(dialog.borrow().text(), "buena");
    h.get_by_label("Aceptar").click();
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(1), Outcome::Answer(1)]);
}

#[test]
fn a_refusal_can_leave_what_was_typed_and_goes_back_to_the_last_field() {
    let (mut h, _, dialog) = harness(master());
    h.run_steps(3);
    h.event(Event::Text("uno".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.event(Event::Text("dos".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    dialog
        .borrow_mut()
        .refuse("Las contraseñas no coinciden.", false);
    h.run_steps(3);
    assert_eq!(dialog.borrow().text(), "uno");
    h.event(Event::Text("tres".to_owned()));
    h.run_steps(3);
    assert_eq!(dialog.borrow().text_of(1), "tres");
}

#[test]
fn a_timed_code_is_read_and_changes_and_the_dialog_can_stay() {
    let dialog = Dialog::new(
        "Código de verificación",
        "ejemplo.es · ana",
        vec![
            Button::new("Cerrar", Kind::Plain),
            Button::new("Copiar", Kind::Suggested),
        ],
        0,
        0,
    )
    .with_timed("123 456", 0.5, "Cambia en 15 s");
    let (mut h, seen, dialog) = harness(dialog);
    h.run_steps(3);
    h.get_by_label("123 456");
    h.get_by_label("Copiar").click();
    h.run_steps(3);
    dialog.borrow_mut().again();
    dialog
        .borrow_mut()
        .set_timed("654 321", 1.0, "Cambia en 30 s");
    h.run_steps(3);
    h.get_by_label("654 321");
    h.get_by_label("Copiar").click();
    h.run_steps(3);
    assert_eq!(answers(&seen), [Outcome::Answer(1), Outcome::Answer(1)]);
}

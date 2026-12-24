// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness(editor: FolderEditor) -> (Harness<'static>, Seen, Rc<RefCell<FolderEditor>>) {
    let editor = Rc::new(RefCell::new(editor));
    let seen = Seen::default();
    let (shown, drawn) = (seen.clone(), editor.clone());
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(vec2(WIDTH, 320.0))
        .build_ui(move |view| {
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
    (h, seen, editor)
}

fn save(name: &str, kind: &'static str, rule: &str) -> Outcome {
    Outcome::Save {
        name: name.to_owned(),
        kind,
        rule: rule.to_owned(),
    }
}

#[test]
fn a_new_folder_takes_its_name_and_enter_makes_it() {
    let (mut h, seen, _) = harness(FolderEditor::new("", "manual", "", true));
    h.run_steps(3);
    h.event(Event::Text("Viajes".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [save("Viajes", "manual", "")]);
}

#[test]
fn a_smart_folder_asks_for_its_rule_and_grows() {
    let (mut h, seen, editor) = harness(FolderEditor::new("Código", "manual", "", false));
    h.run_steps(3);
    let short = editor.borrow().size().y;
    assert!(h.query_by_label("Regla").is_none());
    h.get_by_label("Inteligente: por sitio").click();
    h.run_steps(3);
    assert!(editor.borrow().size().y > short);
    h.get_by_label("Regla").click();
    h.run_steps(3);
    h.event(Event::Text("github.com".to_owned()));
    h.run_steps(3);
    // From one kind of rule to the other the size stays.
    h.get_by_label("Inteligente: por texto").click();
    h.run_steps(3);
    h.get_by_label("Guardar").click();
    h.run_steps(3);
    assert_eq!(
        *seen.borrow(),
        [Outcome::Resized, save("Código", "text", "github.com")]
    );
}

#[test]
fn escape_leaves_it_as_it_was() {
    let (mut h, seen, _) = harness(FolderEditor::new("Lecturas", "nonsense", "", false));
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Close]);
}

#[test]
fn renaming_starts_with_the_whole_name_selected() {
    let (mut h, seen, _) = harness(FolderEditor::new("Carpeta", "manual", "", false));
    h.run_steps(3);
    h.event(Event::Text("Viajes".to_owned()));
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [save("Viajes", "manual", "")]);
}

#[test]
fn escape_on_the_menu_of_the_field_closes_only_the_menu() {
    let (mut h, seen, _) = harness(FolderEditor::new("Lecturas", "manual", "", false));
    h.run_steps(3);
    h.get_by_label("Nombre de la carpeta").click_secondary();
    h.run_steps(3);
    assert!(h.query_by_label("Pegar").is_some());
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Pegar").is_none());
    assert_eq!(*seen.borrow(), []);
    // The keyboard is back in the field: Enter saves from there.
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [save("Lecturas", "manual", "")]);
}

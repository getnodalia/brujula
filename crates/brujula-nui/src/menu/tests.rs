// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::Key;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn item(label: &str, key: usize) -> Entry {
    Entry::Item(Item {
        label: label.to_owned(),
        enabled: true,
        key,
        ..Item::default()
    })
}

fn entries() -> Vec<Entry> {
    vec![
        Entry::Item(Item {
            label: "Nueva pestaña".to_owned(),
            shortcut: "Ctrl+T".to_owned(),
            enabled: true,
            key: 1,
            ..Item::default()
        }),
        Entry::Item(Item {
            label: "Reabrir".to_owned(),
            enabled: false,
            key: 2,
            ..Item::default()
        }),
        Entry::Rule,
        Entry::Submenu {
            label: "Ver".to_owned(),
            entries: vec![
                Entry::Item(Item {
                    label: "Barra lateral".to_owned(),
                    enabled: true,
                    checked: Some(true),
                    key: 3,
                    ..Item::default()
                }),
                item("Acercar", 4),
            ],
        },
        item("Acerca de Brújula", 5),
    ]
}

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness(entries: Vec<Entry>) -> (Harness<'static>, Seen, Rc<RefCell<Menu>>) {
    let menu = Rc::new(RefCell::new(Menu::new(entries)));
    let seen: Seen = Seen::default();
    let (shown, drawn) = (seen.clone(), menu.clone());
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let size = menu.borrow().size();
    let h = Harness::builder()
        .with_size(vec2(size.x, 400.0))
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
    (h, seen, menu)
}

fn press(h: &mut Harness<'_>, keys: &[Key]) {
    for &key in keys {
        h.key_press(key);
        h.run_steps(3);
    }
}

#[test]
fn a_click_chooses_and_what_is_off_cannot_be_chosen() {
    let (mut h, seen, _) = harness(entries());
    h.run_steps(3);
    h.get_by_label("Reabrir").click();
    h.run_steps(3);
    assert!(seen.borrow().is_empty());
    h.get_by_label("Nueva pestaña, Ctrl+T").click();
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Choose(1)]);
}

#[test]
fn a_submenu_takes_the_place_of_the_menu_and_has_a_way_back() {
    let (mut h, seen, menu) = harness(entries());
    h.run_steps(3);
    let tall = menu.borrow().size().y;
    h.get_by_label("Ver, submenú").click();
    h.run_steps(3);
    assert_eq!(*seen.borrow(), [Outcome::Resized]);
    assert!(menu.borrow().size().y < tall);
    assert!(h.query_by_label("Acerca de Brújula").is_none());
    h.get_by_label("Barra lateral");
    h.get_by_label("Volver, Ver").click();
    h.run_steps(3);
    assert_eq!(menu.borrow().size().y, tall);
    h.get_by_label("Acerca de Brújula");
}

#[test]
fn the_keyboard_skips_what_is_off_and_the_lines() {
    let (mut h, seen, _) = harness(entries());
    h.run_steps(3);
    // Down goes to the first, then past the one that is off and the line, to the submenu.
    press(&mut h, &[Key::ArrowDown, Key::ArrowDown, Key::ArrowRight]);
    // In the submenu it starts on the first thing, not on the way back.
    press(&mut h, &[Key::ArrowDown, Key::Enter]);
    assert_eq!(*seen.borrow(), [Outcome::Resized, Outcome::Choose(4)]);
}

#[test]
fn up_from_nothing_is_the_last_and_escape_leaves_one_level_at_a_time() {
    let (mut h, seen, _) = harness(entries());
    h.run_steps(3);
    press(&mut h, &[Key::ArrowUp, Key::Enter]);
    assert_eq!(*seen.borrow(), [Outcome::Choose(5)]);
    seen.borrow_mut().clear();
    // The keyboard is still on the last: one up is the submenu.
    press(&mut h, &[Key::ArrowUp, Key::Enter]);
    press(&mut h, &[Key::Escape]);
    // Back on the submenu that was left: enter goes in again.
    press(&mut h, &[Key::Enter, Key::ArrowLeft, Key::Escape]);
    assert_eq!(
        *seen.borrow(),
        [
            Outcome::Resized,
            Outcome::Resized,
            Outcome::Resized,
            Outcome::Resized,
            Outcome::Close
        ]
    );
}

#[test]
fn keys_that_arrive_together_each_count() {
    let (mut h, seen, _) = harness(entries());
    h.run_steps(3);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::ArrowDown);
    h.key_press(Key::ArrowRight);
    h.run_steps(3);
    press(&mut h, &[Key::Enter]);
    assert_eq!(*seen.borrow(), [Outcome::Resized, Outcome::Choose(3)]);
}

#[test]
fn a_long_menu_stops_growing_and_scrolls_to_what_the_keyboard_is_on() {
    let many = (0..40).map(|i| item(&format!("Carpeta {i}"), i)).collect();
    let (mut h, seen, menu) = harness(many);
    assert_eq!(menu.borrow().size().y, TALLEST);
    h.run_steps(3);
    press(&mut h, &[Key::End, Key::Enter]);
    assert_eq!(*seen.borrow(), [Outcome::Choose(39)]);
    let last = h.get_by_label("Carpeta 39").rect();
    assert!(last.max.y <= 400.0, "{last:?}");
}

#[test]
fn it_is_as_wide_as_what_it_says() {
    let short = Menu::new(vec![item("Cerrar", 0)]).size().x;
    let long = Menu::new(vec![item("Sacar a una ventana flotante de otro sitio", 0)])
        .size()
        .x;
    assert_eq!(short, NARROWEST);
    assert!(long > short && long <= WIDEST);
}

#[test]
fn each_page_is_as_wide_as_its_own_rows() {
    let mut menu = Menu::new(vec![Entry::Submenu {
        label: "Página".to_owned(),
        entries: vec![item("Ocultar un elemento de la página, y algo más", 0)],
    }]);
    assert_eq!(menu.size().x, NARROWEST);
    menu.act(Pressed::Enter(0), false);
    assert!(menu.size().x > NARROWEST);
}

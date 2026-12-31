// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn option(label: &str) -> Choice {
    Choice {
        label: label.to_owned(),
        enabled: true,
        in_group: true,
        ..Choice::default()
    }
}

fn group(label: &str) -> Choice {
    Choice {
        label: label.to_owned(),
        group: true,
        ..Choice::default()
    }
}

/// Two groups; "Santander" is the one chosen and "Oviedo" cannot be.
fn cities() -> Vec<Choice> {
    vec![
        group("Norte"),
        option("Bilbao"),
        Choice {
            selected: true,
            ..option("Santander")
        },
        Choice {
            enabled: false,
            ..option("Oviedo")
        },
        group("Sur"),
        option("Sevilla"),
        option("Cádiz"),
        option("Málaga"),
    ]
}

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness(choices: Vec<Choice>) -> (Harness<'static>, Seen, Rc<RefCell<Picklist>>) {
    let list = Rc::new(RefCell::new(Picklist::new(choices, 240.0)));
    let seen: Seen = Seen::default();
    let (shown, drawn) = (seen.clone(), list.clone());
    let mut tip = None;
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let size = list.borrow().size();
    let mut h = Harness::builder().with_size(size).build_ui(move |view| {
        if !ready {
            view.ctx().set_fonts(fonts.clone());
            look.apply(view.ctx());
            ready = true;
            return;
        }
        if let Some(outcome) = drawn.borrow_mut().ui(view, &look, &mut tip) {
            shown.borrow_mut().push(outcome);
        }
    });
    h.run_steps(3);
    (h, seen, list)
}

fn press(h: &mut Harness<'static>, key: Key) {
    h.key_press(key);
    h.run_steps(2);
}

fn type_text(h: &mut Harness<'static>, text: &str) {
    h.event(Event::Text(text.to_owned()));
    h.run_steps(2);
}

#[test]
fn clicking_an_option_chooses_its_place_in_the_list() {
    let (mut h, seen, _) = harness(cities());
    h.get_by_label("Sevilla").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::Choose(5)]);
}

#[test]
fn group_names_and_disabled_options_cannot_be_chosen() {
    let (mut h, seen, _) = harness(cities());
    h.get_by_label("Oviedo").click();
    h.run_steps(2);
    h.get_by_label("Norte").click();
    h.run_steps(2);
    assert!(seen.borrow().is_empty());
}

#[test]
fn the_keyboard_starts_on_what_is_chosen_and_skips_what_cannot_be() {
    let (mut h, seen, list) = harness(cities());
    assert_eq!(list.borrow().active(), Some(2));
    press(&mut h, Key::ArrowDown);
    assert_eq!(list.borrow().active(), Some(5));
    press(&mut h, Key::Enter);
    assert_eq!(*seen.borrow(), [Outcome::Choose(5)]);
}

#[test]
fn the_ends_of_the_list_stop_the_keyboard() {
    let (mut h, _, list) = harness(cities());
    press(&mut h, Key::End);
    press(&mut h, Key::ArrowDown);
    assert_eq!(list.borrow().active(), Some(7));
    press(&mut h, Key::Home);
    press(&mut h, Key::ArrowUp);
    assert_eq!(list.borrow().active(), Some(1));
}

#[test]
fn escape_closes_without_choosing() {
    let (mut h, seen, _) = harness(cities());
    press(&mut h, Key::Escape);
    assert_eq!(*seen.borrow(), [Outcome::Close]);
}

#[test]
fn typing_goes_to_the_option_that_starts_so_whatever_its_accents() {
    let (mut h, _, list) = harness(cities());
    type_text(&mut h, "c");
    type_text(&mut h, "a");
    assert_eq!(list.borrow().active(), Some(6));
}

#[test]
fn the_same_letter_again_goes_to_the_next_option_with_it() {
    let (mut h, _, list) = harness(cities());
    type_text(&mut h, "s");
    assert_eq!(list.borrow().active(), Some(5));
    type_text(&mut h, "s");
    assert_eq!(list.borrow().active(), Some(2));
}

#[test]
fn a_long_list_opens_on_what_is_chosen_and_scrolls_with_the_keys() {
    let mut numbers: Vec<Choice> = (1..=500)
        .map(|i| Choice {
            in_group: false,
            ..option(&format!("Número {i}"))
        })
        .collect();
    numbers[300].selected = true;
    let (mut h, seen, list) = harness(numbers);
    assert!(list.borrow().size().y <= 420.0);
    assert!(h.query_by_label("Número 301").is_some());
    assert!(h.query_by_label("Número 1").is_none());
    press(&mut h, Key::End);
    assert!(h.query_by_label("Número 500").is_some());
    h.get_by_label("Número 500").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::Choose(499)]);
}

#[test]
fn it_is_at_least_as_wide_as_the_field_it_comes_from() {
    let list = Picklist::new(cities(), 360.0);
    assert!(list.size().x >= 360.0);
    let narrow = Picklist::new(cities(), 20.0);
    assert!(narrow.size().x >= 120.0);
}

#[test]
fn what_the_page_says_about_an_option_shows_beside_the_pointer() {
    let choices = vec![Choice {
        hint: "Solo en verano".to_owned(),
        in_group: false,
        ..option("Refugio")
    }];
    let list = Rc::new(RefCell::new(Picklist::new(choices, 240.0)));
    let said: Rc<RefCell<Option<Tip>>> = Rc::default();
    let (drawn, heard) = (list.clone(), said.clone());
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let size = list.borrow().size();
    let mut h = Harness::builder().with_size(size).build_ui(move |view| {
        if !ready {
            view.ctx().set_fonts(fonts.clone());
            look.apply(view.ctx());
            ready = true;
            return;
        }
        drawn.borrow_mut().ui(view, &look, &mut heard.borrow_mut());
    });
    h.run_steps(3);
    h.get_by_label("Refugio").hover();
    h.run_steps(2);
    let tip = said.borrow().as_ref().map(|t| t.text.clone());
    assert_eq!(tip.as_deref(), Some("Solo en verano"));
}

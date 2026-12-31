// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

const GREEN: Rgb = [0x0c, 0x9a, 0x58];

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness(picker: Picker) -> (Harness<'static>, Seen, Rc<RefCell<Picker>>) {
    let picker = Rc::new(RefCell::new(picker));
    let seen: Seen = Seen::default();
    let (shown, drawn) = (seen.clone(), picker.clone());
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let size = picker.borrow().size();
    let mut h = Harness::builder().with_size(size).build_ui(move |view| {
        if !ready {
            view.ctx().set_fonts(fonts.clone());
            look.apply(view.ctx());
            ready = true;
            return;
        }
        if let Some(outcome) = drawn.borrow_mut().ui(view, &look) {
            shown.borrow_mut().push(outcome);
        }
    });
    h.run_steps(3);
    (h, seen, picker)
}

fn press(h: &mut Harness<'static>, key: Key) {
    h.key_press(key);
    h.run_steps(2);
}

/// Types in the field of the code, which starts with all of it selected.
fn type_text(h: &mut Harness<'static>, text: &str) {
    h.event(Event::Text(text.to_owned()));
    h.run_steps(2);
}

#[test]
fn a_swatch_changes_the_colour_at_once() {
    let (mut h, seen, picker) = harness(Picker::new(GREEN, Vec::new(), false));
    h.get_by_label("#3584e4").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::Color([0x35, 0x84, 0xe4])]);
    assert_eq!(picker.borrow().color(), [0x35, 0x84, 0xe4]);
}

#[test]
fn a_code_typed_in_the_field_is_the_colour_and_enter_keeps_it() {
    let (mut h, seen, picker) = harness(Picker::new(GREEN, Vec::new(), false));
    type_text(&mut h, "#ff8000");
    assert_eq!(picker.borrow().color(), [0xff, 0x80, 0x00]);
    press(&mut h, Key::Enter);
    assert_eq!(
        *seen.borrow(),
        [Outcome::Color([0xff, 0x80, 0x00]), Outcome::Done]
    );
}

#[test]
fn a_code_that_is_not_one_changes_nothing() {
    let (mut h, seen, picker) = harness(Picker::new(GREEN, Vec::new(), false));
    type_text(&mut h, "zz");
    assert_eq!(picker.borrow().color(), GREEN);
    assert!(seen.borrow().is_empty());
}

#[test]
fn escape_and_the_buttons_say_whether_it_stays() {
    let (mut h, seen, _) = harness(Picker::new(GREEN, Vec::new(), false));
    press(&mut h, Key::Escape);
    assert_eq!(*seen.borrow(), [Outcome::Cancel]);
    seen.borrow_mut().clear();
    h.get_by_label("Listo").click();
    h.run_steps(2);
    h.get_by_label("Cancelar").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::Done, Outcome::Cancel]);
}

#[test]
fn the_square_and_the_strip_of_hues_answer_the_keys() {
    let (mut h, _, picker) = harness(Picker::new([255, 0, 0], Vec::new(), false));
    h.get_by_label("Tono").focus();
    h.run_steps(2);
    for _ in 0..10 {
        press(&mut h, Key::ArrowRight);
    }
    let [r, g, b] = picker.borrow().color();
    assert_eq!([r, g, b], [255, 153, 0]);
    h.get_by_label("Saturación y brillo").focus();
    h.run_steps(2);
    for _ in 0..60 {
        press(&mut h, Key::ArrowDown);
    }
    let [r, g, b] = picker.borrow().color();
    assert!(r < 180 && g < 180 && b == 0, "{r} {g} {b}");
}

#[test]
fn dragging_on_the_square_picks_and_keeps_the_hue() {
    let (mut h, seen, picker) = harness(Picker::new([255, 0, 0], Vec::new(), false));
    let square = h.get_by_label("Saturación y brillo").rect();
    let at = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    // To the grey edge and back: red is still red.
    let grey = square.left_top() + egui::vec2(0.0, 1.0);
    let full = square.right_top() + egui::vec2(-0.0, 1.0);
    h.event(at(square.center(), true));
    h.run_steps(1);
    h.event(Event::PointerMoved(grey));
    h.run_steps(1);
    h.event(Event::PointerMoved(full));
    h.run_steps(1);
    h.event(at(full, false));
    h.run_steps(2);
    let [r, g, b] = picker.borrow().color();
    assert!(r >= 250 && g <= 8 && b <= 8, "{r} {g} {b}");
    assert!(seen.borrow().iter().all(|o| matches!(o, Outcome::Color(_))));
    assert!(!seen.borrow().is_empty());
}

#[test]
fn colours_used_before_are_offered_again() {
    let (mut h, seen, _) = harness(Picker::new(GREEN, vec![[1, 2, 3]], false));
    h.get_by_label("#010203").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::Color([1, 2, 3])]);
}

#[test]
fn the_eyedropper_is_offered_only_where_there_is_one() {
    let (h, _, _) = harness(Picker::new(GREEN, Vec::new(), false));
    assert!(h.query_by_label("Coger un color de la pantalla").is_none());
    let (mut h, seen, picker) = harness(Picker::new(GREEN, Vec::new(), true));
    h.get_by_label("Coger un color de la pantalla").click();
    h.run_steps(2);
    assert_eq!(*seen.borrow(), [Outcome::FromScreen]);
    picker.borrow_mut().set([9, 8, 7]);
    h.run_steps(2);
    assert_eq!(picker.borrow().color(), [9, 8, 7]);
}

#[test]
fn a_short_code_counts_when_enter_keeps_it() {
    let (mut h, seen, picker) = harness(Picker::new(GREEN, Vec::new(), false));
    type_text(&mut h, "#f80");
    press(&mut h, Key::Enter);
    assert_eq!(picker.borrow().color(), [0xff, 0x88, 0x00]);
    assert_eq!(seen.borrow().last(), Some(&Outcome::Done));
}

#[test]
fn codes_are_read_with_and_without_the_sign() {
    assert_eq!(parse(" #0C9a58 "), Some(GREEN));
    assert_eq!(parse("fff"), Some([255, 255, 255]));
    assert_eq!(parse("#12345"), None);
    assert_eq!(parse("#12345g"), None);
    assert_eq!(parse("+1+2+3"), None);
    assert_eq!(hex(GREEN), "#0c9a58");
}

#[test]
fn the_colour_just_used_goes_first_and_only_once() {
    let mut recent: Vec<Rgb> = (0..RECENT as u8).map(|i| [i, i, i]).collect();
    remember(&mut recent, [3, 3, 3]);
    assert_eq!(recent[..2], [[3, 3, 3], [0, 0, 0]]);
    assert_eq!(recent.len(), RECENT);
    remember(&mut recent, GREEN);
    assert_eq!(recent[0], GREEN);
    assert_eq!(recent.len(), RECENT);
}

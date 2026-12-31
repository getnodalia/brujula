// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

struct Page {
    harness: Harness<'static>,
    loaded: Rc<Cell<f32>>,
    filled: Rc<Cell<f32>>,
}

fn page(still: bool) -> Page {
    let look = Look::new(false, "#0c9a58", still);
    let (loaded, filled) = (Rc::new(Cell::new(0.2)), Rc::new(Cell::new(0.0)));
    let (asked, drawn) = (loaded.clone(), filled.clone());
    let mut harness = Harness::builder()
        .with_size(egui::vec2(400.0, HEIGHT))
        .with_step_dt(0.05)
        .build_ui(move |ui| drawn.set(show(ui, &look, asked.get())));
    harness.run();
    Page {
        harness,
        loaded,
        filled,
    }
}

#[test]
fn it_is_filled_as_far_as_the_page_has_loaded() {
    let page = page(false);
    assert_eq!(page.filled.get(), 0.2);
    page.harness.get_by_label("Cargando la página");
}

#[test]
fn it_grows_smoothly() {
    let mut page = page(false);
    page.loaded.set(0.8);
    page.harness.step();
    page.harness.step();
    let midway = page.filled.get();
    assert!(midway > 0.2 && midway < 0.8, "{midway}");
    page.harness.run();
    assert_eq!(page.filled.get(), 0.8);
}

#[test]
fn a_new_page_starts_over_at_once() {
    let mut page = page(false);
    page.loaded.set(0.05);
    page.harness.step();
    assert_eq!(page.filled.get(), 0.05);
}

#[test]
fn with_less_movement_it_jumps() {
    let mut page = page(true);
    page.loaded.set(0.8);
    page.harness.step();
    assert_eq!(page.filled.get(), 0.8);
}

#[test]
fn what_is_out_of_range_stays_on_the_line() {
    let mut page = page(true);
    for (given, filled) in [(1.7, 1.0), (-3.0, 0.0), (f32::NAN, 0.0)] {
        page.loaded.set(given);
        page.harness.step();
        assert_eq!(page.filled.get(), filled, "{given}");
    }
}

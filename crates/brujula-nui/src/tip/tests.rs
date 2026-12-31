// SPDX-License-Identifier: GPL-3.0-or-later

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn look() -> Look {
    Look::new(false, "#0c9a58", false)
}

fn measure(text: &str) -> Vec2 {
    size(&Ruler::new(), &look(), text)
}

#[test]
fn a_short_tip_is_one_line_as_wide_as_its_words() {
    let one = measure("Atrás");
    assert!(one.x > 10.0 && one.x < 80.0, "{one:?}");
    assert!(one.y > 10.0 && one.y < 24.0, "{one:?}");
    assert!(measure("Atrás y adelante").x > one.x);
}

#[test]
fn a_long_one_takes_more_lines_and_no_more_width() {
    let line = measure("a").y;
    let long = measure(&"una pestaña con un título que no se acaba ".repeat(3));
    assert!(long.x <= WORDS + 1.0, "{long:?}");
    assert!(long.y > line * 1.5, "{long:?}");
}

#[test]
fn an_address_without_spaces_is_cut_into_lines() {
    let address = format!("https://example.com/{}", "a".repeat(200));
    let size = measure(&address);
    assert!(size.x <= WORDS + 1.0, "{size:?}");
    assert!(size.y > measure("a").y * 1.5, "{size:?}");
}

#[test]
fn an_endless_one_stops_after_a_few_lines() {
    let line = measure("a").y;
    let endless = measure(&"data:text/html,".repeat(2000));
    assert!(endless.y <= line * (LINES as f32 + 0.5), "{endless:?}");
}

#[test]
fn what_is_drawn_reads_as_its_words() {
    let look = look();
    let fonts = crate::look::fonts();
    let mut ready = false;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(120.0, 24.0))
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            show(view, &look, "Atrás");
        });
    harness.run();
    harness.get_by_label("Atrás");
}

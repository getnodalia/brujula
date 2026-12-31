// SPDX-License-Identifier: GPL-3.0-or-later
//! What is said about the thing under the pointer. The browser makes room for it before it is on
//! screen, so it says how big it is.

use std::sync::Arc;

use egui::epaint::text::LayoutJob;
use egui::{Galley, Id, Role, Sense, Ui, Vec2, WidgetInfo};

use crate::look::Look;
use crate::notice::Ruler;

/// How wide the words go before they take another line.
const WORDS: f32 = 320.0;
/// And how many lines there are at most.
const LINES: usize = 4;

fn laid_out(ui: &Ui, look: &Look, text: &str, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), look.regular(12.5), look.ink, width);
    job.wrap.max_rows = LINES;
    ui.painter().layout_job(job)
}

/// How big `text` is as a tip.
pub fn size(ruler: &Ruler, look: &Look, text: &str) -> Vec2 {
    let mut size = Vec2::ZERO;
    ruler.pass(|ui| size = laid_out(ui, look, text, WORDS).size().ceil());
    size
}

/// Draws `text` over the whole of `ui`.
pub fn show(ui: &mut Ui, look: &Look, text: &str) {
    let area = ui.max_rect();
    // A point over what was measured, so rounding never adds a line.
    let galley = laid_out(ui, look, text, area.width() + 1.0);
    ui.painter().galley(area.min, galley, look.ink);
    ui.interact(area, Id::unique("brujula-tip"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
}

#[cfg(test)]
mod tests;

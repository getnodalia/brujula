// SPDX-License-Identifier: GPL-3.0-or-later
//! The line along the top of the page that says how much of it has loaded.

use egui::{CornerRadius, Id, Role, Sense, Ui, WidgetInfo};

use crate::look::Look;

/// How tall the line is.
pub const HEIGHT: f32 = 2.0;
/// How long it takes to grow to where the page is, in seconds.
const GROWS: f32 = 0.2;

/// Draws the line with `fraction` of the page loaded, and says how much of it was filled.
pub fn show(ui: &mut Ui, look: &Look, fraction: f32) -> f32 {
    let loaded = if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    };
    let id = Id::unique("brujula-progress");
    let before = ui.data(|d| d.get_temp::<f32>(id));
    ui.data_mut(|d| d.insert_temp(id, loaded));
    // Less than before is another page: it does not run backwards to get there.
    let onwards = before.is_some_and(|before| loaded >= before);
    let time = if look.still || !onwards { 0.0 } else { GROWS };
    let filled = ui.ctx().animate_value_with_time(id, loaded, time);

    let area = ui.max_rect();
    let mut line = area;
    line.set_width(area.width() * filled);
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, look.accent);
    ui.interact(area, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, "Cargando la página"));
    filled
}

#[cfg(test)]
mod tests;

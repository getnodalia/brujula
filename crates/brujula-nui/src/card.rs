// SPDX-License-Identifier: GPL-3.0-or-later
//! What is over a page shown on its own, in the Peek card or in the small window: its title,
//! the button that keeps it in a tab and the one that closes it. And the note left where a tab
//! that floats was.

use egui::{pos2, vec2, CornerRadius, Id, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo};

use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line};
use crate::tabbar::Tip;

/// The height of the header.
pub const HEIGHT: f32 = 46.0;
/// The size of the note.
pub const NOTE: Vec2 = vec2(360.0, 90.0);
const BUTTON: f32 = 32.0;
const PAD: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Keep,
    Close,
}

/// Draws the header over the whole of `ui` and says what the person did. `keep` names the button
/// that takes the page to a tab; `tip` is left with what to say about the one under the pointer.
pub fn header(
    ui: &mut Ui,
    look: &Look,
    title: &str,
    keep: &str,
    tip: &mut Option<Tip>,
) -> Option<Outcome> {
    let area = ui.max_rect();
    let middle = area.center().y;
    let close = Rect::from_center_size(
        pos2(area.right() - 8.0 - BUTTON / 2.0, middle),
        vec2(BUTTON, BUTTON),
    );
    let width = text_width(ui, look, keep) + 24.0;
    let tab = Rect::from_min_size(
        pos2(close.left() - 6.0 - width, middle - BUTTON / 2.0),
        vec2(width, BUTTON),
    );
    let room = (tab.left() - 8.0 - area.left() - PAD).max(0.0);
    let left = pos2(area.left() + PAD, middle);
    line(ui, left, room, title, look.medium(13.5), look.ink);
    let shown = Rect::from_min_size(pos2(left.x, area.top()), vec2(room, area.height()));
    ui.interact(shown, Id::unique("brujula-card-title"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    let mut outcome = None;
    if button(ui, look, tab, keep).clicked() {
        outcome = Some(Outcome::Keep);
    }
    words(ui, look, tab, keep);
    let name = "Cerrar (Esc)";
    let response = button(ui, look, close, name);
    icon(
        ui,
        Rect::from_center_size(close.center(), vec2(12.0, 12.0)),
        "close",
        look.ink,
    );
    *tip = Tip::over(&response, name);
    if response.clicked() {
        outcome = Some(Outcome::Close);
    }
    outcome
}

/// Draws the note over the whole of `ui`: `text` and under it a button, `back`. Says whether
/// that was pressed.
pub fn note(ui: &mut Ui, look: &Look, text: &str, back: &str) -> bool {
    let area = ui.max_rect();
    let middle = area.center().x;
    let width = text_width(ui, look, text).min(area.width());
    let left = pos2(middle - width / 2.0, area.top() + 18.0);
    line(ui, left, width, text, look.medium(13.5), look.ink);
    let shown = Rect::from_min_size(pos2(area.left(), area.top()), vec2(area.width(), 36.0));
    ui.interact(shown, Id::unique("brujula-card-note"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let width = text_width(ui, look, back) + 32.0;
    let at = Rect::from_min_size(
        pos2(middle - width / 2.0, area.bottom() - 4.0 - 36.0),
        vec2(width, 36.0),
    );
    ui.painter()
        .rect_filled(at, CornerRadius::same(18), look.sunken);
    let pressed = button(ui, look, at, back).clicked();
    words(ui, look, at, back);
    pressed
}

pub(crate) fn text_width(ui: &Ui, look: &Look, text: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), look.medium(13.5), look.ink);
    galley.size().x.ceil()
}

pub(crate) fn words(ui: &Ui, look: &Look, at: Rect, text: &str) {
    ui.painter().text(
        at.center(),
        egui::Align2::CENTER_CENTER,
        text,
        look.medium(13.5),
        look.ink,
    );
}

/// The ground of a button: what lights up under the pointer and takes the keyboard.
pub(crate) fn button(ui: &mut Ui, look: &Look, at: Rect, name: &str) -> Response {
    let response = ui.interact(at, Id::unique(("brujula-card", name)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let radius = CornerRadius::same((at.height() / 2.0) as u8);
    if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    response
}

#[cfg(test)]
mod tests;

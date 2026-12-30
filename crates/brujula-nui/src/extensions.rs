// SPDX-License-Identifier: GPL-3.0-or-later
//! The list in the popover of the extensions button. The browser says which there are; this
//! draws them and says which was pressed.

use egui::{
    pos2, vec2, CornerRadius, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Stroke,
    TextureHandle, Ui, UiBuilder, Vec2, WidgetInfo,
};

use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line, picture};

/// The list is this wide, and wider for a long name, up to `WIDEST`.
const WIDTH: f32 = 272.0;
const WIDEST: f32 = 440.0;
/// What a letter of a name takes, and a row besides its name.
const LETTER: f32 = 6.4;
const BESIDES: f32 = 62.0;
const ROW: f32 = 36.0;
const RULE: f32 = 9.0;
const PAD: f32 = 6.0;
/// The tallest the list of extensions gets before it scrolls.
const TALLEST: f32 = 380.0;

pub struct Row {
    pub id: String,
    pub name: String,
    pub badge: String,
    /// It has a button or a popup of its own.
    pub usable: bool,
    pub icon: Option<TextureHandle>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Open(String),
    Manage,
    Close,
}

/// The size of the whole popover for extensions called this.
pub fn size<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> Vec2 {
    let list = (names.len() as f32 * ROW).min(TALLEST);
    let longest = names.map(|n| n.chars().count()).max().unwrap_or_default();
    let width = (longest as f32 * LETTER + BESIDES).clamp(WIDTH, WIDEST);
    vec2(width, PAD + list + RULE + ROW + PAD)
}

/// Draws over the whole of `ui` and says what the person did.
pub fn ui(ui: &mut Ui, look: &Look, rows: &[Row]) -> Option<Outcome> {
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        return Some(Outcome::Close);
    }
    let area = ui.max_rect().shrink(PAD);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let mut outcome = None;
    let list = Rect::from_min_size(
        area.min,
        vec2(area.width(), (rows.len() as f32 * ROW).min(TALLEST)),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    child.set_clip_rect(list.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt("brujula-extensions")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            for row in rows {
                let (slot, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if extension(ui, look, slot, row) {
                    outcome = Some(Outcome::Open(row.id.clone()));
                }
            }
        });
    ui.painter().hline(
        area.x_range().shrink(4.0),
        list.bottom() + RULE / 2.0,
        Stroke::new(1.0, look.line),
    );
    let manage = Rect::from_min_size(
        pos2(area.left(), list.bottom() + RULE),
        vec2(area.width(), ROW),
    );
    if pressed(
        ui,
        look,
        manage,
        Id::unique("brujula-extensions-manage"),
        "Administrar extensiones",
        true,
    ) {
        outcome = Some(Outcome::Manage);
    }
    line(
        ui,
        pos2(manage.left() + 10.0, manage.center().y),
        manage.width() - 20.0,
        "Administrar extensiones",
        look.medium(13.0),
        look.ink,
    );
    outcome
}

/// The hover, focus and name of a row. Says whether it was pressed.
fn pressed(ui: &mut Ui, look: &Look, at: Rect, id: Id, name: &str, usable: bool) -> bool {
    let sense = if usable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(at, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, usable, name));
    let radius = CornerRadius::same(8);
    if usable && response.hovered() {
        ui.painter().rect_filled(at, radius, look.hover);
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    usable && response.clicked()
}

fn extension(ui: &mut Ui, look: &Look, at: Rect, row: &Row) -> bool {
    let id = Id::unique(("brujula-extension", &row.id));
    let name = if row.badge.is_empty() {
        row.name.clone()
    } else {
        format!("{}, {}", row.name, row.badge)
    };
    let clicked = pressed(ui, look, at, id, &name, row.usable);
    let dim = if row.usable { 1.0 } else { 0.4 };
    let ink = look.ink.gamma_multiply(dim);
    let mark = Rect::from_center_size(pos2(at.left() + 20.0, at.center().y), vec2(20.0, 20.0));
    match &row.icon {
        Some(texture) => picture(ui, mark, texture, dim),
        None => icon(ui, mark.shrink(2.0), "blocks", ink),
    }
    let mut right = at.right() - 10.0;
    if !row.badge.is_empty() {
        let drawn = ui.painter().text(
            pos2(right, at.center().y),
            egui::Align2::RIGHT_CENTER,
            &row.badge,
            look.regular(12.0),
            look.faint,
        );
        right = drawn.left() - 8.0;
    }
    let left = mark.right() + 10.0;
    line(
        ui,
        pos2(left, at.center().y),
        (right - left).max(0.0),
        &row.name,
        look.regular(13.0),
        ink,
    );
    clicked
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! «¿Quién navega?»: a card for each profile of the computer, with its picture and its name. The
//! window has no title bar, so this draws its close button, and dragging an empty part moves it.

use egui::{
    pos2, vec2, CornerRadius, Id, Rect, Role, ScrollArea, Sense, TextureHandle, Ui, UiBuilder,
    WidgetInfo,
};

use crate::floating;
use crate::look::Look;
use crate::sidebar::{focus_ring, icon, one_line, picture};
use crate::tabbar::Tip;

const HEADING: &str = "¿Quién navega?";
const PER_ROW: usize = 4;
const CARD: egui::Vec2 = vec2(150.0, 152.0);
const BETWEEN: f32 = 18.0;
const FACE: f32 = 96.0;
/// How much a face grows under the pointer.
const GROWN: f32 = 1.06;
const TITLE: f32 = 40.0;
const UNDER_TITLE: f32 = 28.0;
const AROUND: f32 = 32.0;
const LOCK: f32 = 14.0;

/// One profile as it is shown.
pub struct Face {
    pub name: String,
    pub locked: bool,
    pub picture: Option<TextureHandle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The profile at this place.
    Pick(usize),
    Close,
    Move,
}

/// Draws over the whole of `ui` and says what the person did; `tip` is left with the name under
/// the pointer, which a long one does not show whole.
pub fn ui(ui: &mut Ui, look: &Look, faces: &[Face], tip: &mut Option<Tip>) -> Option<Outcome> {
    let area = ui.max_rect();
    let mut outcome = None;
    if floating::drag(ui, area) == Some(floating::Outcome::MoveWindow) {
        outcome = Some(Outcome::Move);
    }
    *tip = None;

    let fit = ((area.width() - AROUND + BETWEEN) / (CARD.x + BETWEEN)).max(1.0) as usize;
    let per_row = faces.len().min(PER_ROW).min(fit).max(1);
    let rows = faces.len().div_ceil(per_row) as f32;
    let height = TITLE + UNDER_TITLE + rows * CARD.y + (rows - 1.0).max(0.0) * BETWEEN;

    let mut inside = ui.new_child(UiBuilder::new().max_rect(area));
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(&mut inside, |ui| {
            let top = ui.max_rect().top() + ((area.height() - height) / 2.0).max(AROUND);
            let middle = area.center().x;
            let title = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), TITLE));
            ui.painter().text(
                title.center(),
                egui::Align2::CENTER_CENTER,
                HEADING,
                look.strong(28.0),
                look.ink,
            );
            ui.interact(title, Id::unique("brujula-who-title"), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, HEADING));
            for (row, line) in faces.chunks(per_row).enumerate() {
                let n = line.len() as f32;
                let left = middle - (n * CARD.x + (n - 1.0) * BETWEEN) / 2.0;
                let y = top + TITLE + UNDER_TITLE + row as f32 * (CARD.y + BETWEEN);
                for (column, face) in line.iter().enumerate() {
                    let x = left + column as f32 * (CARD.x + BETWEEN);
                    let at = Rect::from_min_size(pos2(x, y), CARD);
                    let place = row * per_row + column;
                    if card(ui, look, at, place, face, tip) {
                        outcome = Some(Outcome::Pick(place));
                    }
                }
            }
            ui.allocate_rect(
                Rect::from_min_max(ui.max_rect().min, pos2(area.right(), top + height + AROUND)),
                Sense::hover(),
            );
        });

    let close = Rect::from_center_size(
        pos2(area.right() - 24.0, area.top() + 24.0),
        vec2(floating::ROUND, floating::ROUND),
    );
    let name = ("Cerrar", "window-close");
    if floating::round(ui, look, close, name, floating::Outcome::Close).is_some() {
        outcome = Some(Outcome::Close);
    }
    outcome
}

/// One profile; says whether it was picked.
fn card(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    place: usize,
    face: &Face,
    tip: &mut Option<Tip>,
) -> bool {
    let response = ui.interact(at, Id::unique(("brujula-who", place)), Sense::click());
    let said = if face.locked {
        format!("{}, con contraseña", face.name)
    } else {
        face.name.clone()
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
    let radius = CornerRadius::same(18);
    if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.06));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    let grown = if response.hovered() { GROWN } else { 1.0 };
    let middle = pos2(at.center().x, at.top() + 14.0 + FACE / 2.0);
    let disc = Rect::from_center_size(middle, vec2(FACE, FACE) * grown);
    match &face.picture {
        Some(texture) => picture(ui, disc, texture, 1.0),
        None => {
            ui.painter()
                .circle_filled(disc.center(), disc.width() / 2.0, look.accent);
        }
    }

    let lock = if face.locked { LOCK + 6.0 } else { 0.0 };
    let job = one_line(
        &face.name,
        look.medium(16.0),
        look.ink,
        at.width() - 16.0 - lock,
    );
    let galley = ui.painter().layout_job(job);
    let y = at.top() + 14.0 + FACE + 18.0;
    let left = at.center().x - (lock + galley.size().x) / 2.0;
    if face.locked {
        let mark = Rect::from_center_size(pos2(left + LOCK / 2.0, y), vec2(LOCK, LOCK));
        icon(ui, mark, "lock", look.ink);
    }
    let from = pos2(left + lock, y - galley.size().y / 2.0);
    ui.painter().galley(from, galley, look.ink);
    if response.hovered() {
        *tip = Tip::over(&response, &face.name);
    }
    response.clicked()
}

#[cfg(test)]
mod tests;

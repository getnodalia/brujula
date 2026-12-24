// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of downloads, in the popover of its button. The browser says how each one goes;
//! this draws it and says what was pressed.

use egui::{
    pos2, vec2, Align2, CornerRadius, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Ui,
    UiBuilder, Vec2, WidgetInfo,
};

use crate::library::middle;
use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line};

const WIDTH: f32 = 340.0;
const HEAD: f32 = 44.0;
const ROW: f32 = 58.0;
/// The tallest the list gets before it scrolls.
const TALLEST: f32 = 380.0;
const EMPTY: f32 = 56.0;
const NONE: &str = "Todavía no has descargado nada.";

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub id: u64,
    pub name: String,
    /// How it goes, or how it ended.
    pub status: String,
    pub running: bool,
    /// How much has arrived, from 0 to 1; `None` while the size is not known.
    pub fraction: Option<f32>,
    /// It arrived and can be opened.
    pub done: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Model {
    /// Newest first.
    pub rows: Vec<Row>,
    /// Every row is drawn, even out of sight, for a screen reader.
    pub every_row: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Take what has finished off the list.
    Clear,
    Cancel(u64),
    Open(u64),
    /// Show it in its folder.
    Folder(u64),
    Close,
}

/// The size of the whole popover for this list.
pub fn size(model: &Model) -> Vec2 {
    let list = if model.rows.is_empty() {
        EMPTY
    } else {
        (model.rows.len() as f32 * ROW).min(TALLEST)
    };
    vec2(WIDTH, HEAD + list + 8.0)
}

/// Draws over the whole of `ui` and says what the person did.
pub fn ui(ui: &mut Ui, look: &Look, model: &Model) -> Option<Outcome> {
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        return Some(Outcome::Close);
    }
    let area = ui.max_rect();
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let mut outcome = None;
    line(
        ui,
        pos2(area.left() + 16.0, area.top() + HEAD / 2.0),
        (area.width() - 120.0).max(0.0),
        "Descargas",
        look.strong(15.0),
        look.ink,
    );
    let clear = Rect::from_min_size(
        pos2(area.right() - 82.0, area.top() + 8.0),
        vec2(70.0, 28.0),
    );
    let response = ui.interact(clear, Id::unique("brujula-downloads-clear"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Limpiar"));
    let radius = CornerRadius::same(9);
    if response.hovered() {
        ui.painter()
            .rect_filled(clear, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, clear, radius);
    }
    ui.painter().text(
        clear.center(),
        Align2::CENTER_CENTER,
        "Limpiar",
        look.medium(12.5),
        look.ink,
    );
    if response
        .on_hover_text("Quita de la lista lo que ya terminó")
        .clicked()
    {
        outcome = Some(Outcome::Clear);
    }

    let list = Rect::from_min_max(pos2(area.left(), area.top() + HEAD), area.max);
    if model.rows.is_empty() {
        ui.painter().text(
            pos2(list.center().x, list.top() + EMPTY / 2.0),
            Align2::CENTER_CENTER,
            NONE,
            look.regular(12.5),
            look.faint,
        );
        ui.interact(list, Id::unique("brujula-downloads-none"), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, NONE));
        return outcome;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    child.set_clip_rect(list.intersect(ui.clip_rect()));
    ScrollArea::vertical()
        .id_salt("brujula-downloads")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            for row in &model.rows {
                let (slot, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if model.every_row || ui.is_rect_visible(slot) {
                    outcome = download(ui, look, slot.shrink2(vec2(12.0, 2.0)), row).or(outcome);
                }
            }
        });
    outcome
}

/// One download: its name, how it goes and what can be done with it.
fn download(ui: &mut Ui, look: &Look, rect: Rect, row: &Row) -> Option<Outcome> {
    let id = Id::unique(("brujula-download", row.id));
    let spoken = format!("{}, {}", row.name, row.status);
    ui.interact(rect, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.as_str()));
    icon(
        ui,
        Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(20.0, 20.0)),
        "file",
        look.quiet,
    );
    let buttons = if row.running {
        vec![("close", "Cancelar la descarga", Outcome::Cancel(row.id))]
    } else if row.done {
        vec![
            ("folder", "Mostrar en la carpeta", Outcome::Folder(row.id)),
            ("export", "Abrir", Outcome::Open(row.id)),
        ]
    } else {
        Vec::new()
    };
    let mut outcome = None;
    let mut right = rect.right();
    for (i, (name, label, what)) in buttons.into_iter().enumerate() {
        let at = Rect::from_center_size(pos2(right - 14.0, rect.center().y), vec2(28.0, 28.0));
        right = at.left() - 2.0;
        let response = ui.interact(at, id.with(i), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, true, format!("{label}: {}", row.name))
        });
        let radius = CornerRadius::same(9);
        if response.hovered() {
            ui.painter()
                .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
        }
        if response.has_focus() {
            focus_ring(ui, look, at, radius);
        }
        icon(ui, at.shrink(6.0), name, look.ink);
        if response.on_hover_text(label).clicked() {
            outcome = Some(what);
        }
    }
    let left = rect.left() + 28.0;
    let width = (right - 4.0 - left).max(0.0);
    let font = look.medium(12.5);
    let name = middle(ui, &row.name, &font, width);
    let y = rect.center().y;
    let (above, below) = if row.running {
        (14.0, 14.0)
    } else {
        (9.0, 9.0)
    };
    line(ui, pos2(left, y - above), width, &name, font, look.ink);
    if row.running {
        bar(
            ui,
            look,
            Rect::from_min_size(pos2(left, y - 2.0), vec2(width, 4.0)),
            row.fraction,
        );
    }
    line(
        ui,
        pos2(left, y + below),
        width,
        &row.status,
        look.regular(11.0),
        look.faint,
    );
    outcome
}

/// How much has arrived. With no size to compare with, a piece goes to and fro.
fn bar(ui: &Ui, look: &Look, track: Rect, fraction: Option<f32>) {
    let radius = CornerRadius::same(2);
    ui.painter().rect_filled(track, radius, look.sunken);
    let filled = match fraction {
        Some(part) => Rect::from_min_size(
            track.min,
            vec2(track.width() * part.clamp(0.0, 1.0), track.height()),
        ),
        None if look.still => {
            ui.painter()
                .rect_filled(track, radius, look.accent.gamma_multiply(0.4));
            return;
        }
        None => {
            ui.ctx().request_repaint();
            let piece = track.width() * 0.3;
            let phase = (ui.input(|i| i.time) % 1.6) as f32 / 0.8;
            let along = if phase > 1.0 { 2.0 - phase } else { phase };
            Rect::from_min_size(
                pos2(track.left() + along * (track.width() - piece), track.top()),
                vec2(piece, track.height()),
            )
        }
    };
    ui.painter().rect_filled(filled, radius, look.accent);
}

#[cfg(test)]
mod tests;

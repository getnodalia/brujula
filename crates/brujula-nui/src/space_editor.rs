// SPDX-License-Identifier: GPL-3.0-or-later
//! The name, the icon and the colour of a space, in the popover of its button.

use brujula_core::settings::parse_hex_color;
use brujula_core::spaces::PALETTE;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Frame, Id, Key, Modifiers, Rect, Role, Sense,
    Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo,
};

use crate::bottom::space_icon;
use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::{focus_ring, icon};

const MARGIN: f32 = 12.0;
const GAP: f32 = 10.0;
const WIDTH: f32 = 272.0;
const FIELD: f32 = 34.0;
const PER_LINE: usize = 6;
const CELL: f32 = 34.0;
const CELL_GAP: f32 = 2.0;
const DOT: f32 = 22.0;
const BUTTON: f32 = 32.0;
/// The longest name a space takes.
const NAME: usize = 24;

fn lines() -> usize {
    brujula_core::icons::all().len().div_ceil(PER_LINE)
}

/// The size of the whole popover.
pub fn size() -> Vec2 {
    let grid = lines() as f32 * (CELL + CELL_GAP) - CELL_GAP;
    vec2(
        WIDTH,
        2.0 * MARGIN + FIELD + GAP + grid + GAP + DOT + GAP + BUTTON + 4.0 + BUTTON,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Save {
        name: String,
        icon: String,
        color: String,
    },
    Delete,
    Edit(Edit),
    Close,
}

pub struct SpaceEditor {
    name: String,
    icon: String,
    color: String,
    /// The last space cannot be removed.
    can_delete: bool,
    fresh: bool,
}

impl SpaceEditor {
    /// Edits a space that has this name, icon and colour now.
    pub fn new(name: &str, icon: &str, color: &str, can_delete: bool) -> Self {
        let icon = if brujula_core::icons::is_known(icon) {
            icon
        } else {
            brujula_core::icons::DEFAULT
        };
        Self {
            name: name.to_owned(),
            icon: icon.to_owned(),
            color: color.to_owned(),
            can_delete,
            fresh: true,
        }
    }

    fn save(&self) -> Outcome {
        Outcome::Save {
            name: self.name.clone(),
            icon: self.icon.clone(),
            color: self.color.clone(),
        }
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            return Some(Outcome::Close);
        }
        let area = ui.max_rect().shrink(MARGIN);
        let field = Rect::from_min_size(area.min, vec2(area.width(), FIELD));
        let mut outcome = self.name(ui, look, field);
        let mut top = field.bottom() + GAP;
        self.icons(ui, look, pos2(area.center().x, top));
        top += lines() as f32 * (CELL + CELL_GAP) - CELL_GAP + GAP;
        self.colors(ui, look, pos2(area.center().x, top));
        top += DOT + GAP;

        let save = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), BUTTON));
        if button(ui, look, save, "Guardar", look.accent, Color32::WHITE, true) {
            outcome = Some(self.save());
        }
        let delete = save.translate(vec2(0.0, BUTTON + 4.0));
        let red = Color32::from_rgb(229, 72, 77);
        if button(
            ui,
            look,
            delete,
            "Eliminar espacio",
            Color32::TRANSPARENT,
            red,
            self.can_delete,
        ) {
            outcome = Some(Outcome::Delete);
        }
        outcome
    }

    fn name(&mut self, ui: &mut Ui, look: &Look, field: Rect) -> Option<Outcome> {
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(field, radius, look.sunken);
        let inner = field.shrink2(vec2(10.0, 0.0));
        let id = Id::unique("brujula-space-name");
        let edit = TextEdit::singleline(&mut self.name)
            .id(id)
            .frame(Frame::NONE)
            .font(look.regular(13.5))
            .text_color(look.ink)
            .hint_text(
                egui::RichText::new("Nombre")
                    .font(look.regular(13.5))
                    .color(look.faint),
            )
            .char_limit(NAME)
            .desired_width(inner.width())
            .align(Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = field::keeping_selection(ui, id, |ui| ui.put(inner, edit));
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Nombre"));
        if response.has_focus() {
            ui.painter().rect_stroke(
                field,
                radius,
                Stroke::new(1.5, look.accent),
                StrokeKind::Inside,
            );
        }
        if self.fresh {
            self.fresh = false;
            response.request_focus();
            ui.ctx().request_repaint();
        }
        if let Some(edit) = field::menu(&response) {
            return Some(Outcome::Edit(edit));
        }
        // A field gives the keyboard up on Enter: that saves.
        (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))).then(|| self.save())
    }

    fn icons(&mut self, ui: &mut Ui, look: &Look, top: egui::Pos2) {
        let width = PER_LINE as f32 * (CELL + CELL_GAP) - CELL_GAP;
        for (i, choice) in brujula_core::icons::all().iter().enumerate() {
            let at = Rect::from_min_size(
                pos2(
                    top.x - width / 2.0 + (i % PER_LINE) as f32 * (CELL + CELL_GAP),
                    top.y + (i / PER_LINE) as f32 * (CELL + CELL_GAP),
                ),
                vec2(CELL, CELL),
            );
            let chosen = self.icon == choice.id;
            let response = ui.interact(
                at,
                Id::unique(("brujula-space-icon", choice.id)),
                Sense::click(),
            );
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, choice.label));
            let radius = CornerRadius::same(8);
            if chosen {
                ui.painter().rect_filled(at, radius, look.accent_soft);
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
            }
            if response.has_focus() {
                focus_ring(ui, look, at, radius);
            }
            space_icon(
                ui.painter(),
                Rect::from_center_size(at.center(), vec2(17.0, 17.0)),
                choice.id,
                if chosen { look.accent } else { look.ink },
            );
            if response.on_hover_text(choice.label).clicked() {
                choice.id.clone_into(&mut self.icon);
            }
        }
    }

    /// The colour that tints the sidebar while the space is in front; the first is none.
    fn colors(&mut self, ui: &mut Ui, look: &Look, top: egui::Pos2) {
        let count = PALETTE.len() + 1;
        let step = DOT + 6.0;
        let width = count as f32 * step - 6.0;
        for (i, hex) in std::iter::once("").chain(PALETTE).enumerate() {
            let center = pos2(
                top.x - width / 2.0 + i as f32 * step + DOT / 2.0,
                top.y + DOT / 2.0,
            );
            let at = Rect::from_center_size(center, vec2(DOT, DOT));
            let chosen = self.color == hex;
            let name = if hex.is_empty() { "Sin color" } else { hex };
            let response = ui.interact(at, Id::unique(("brujula-space-color", i)), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, name));
            let grow = if response.hovered() { 1.5 } else { 0.0 };
            match parse_hex_color(hex).and_then(|h| Color32::from_hex(&h).ok()) {
                Some(color) => {
                    ui.painter()
                        .circle_filled(center, DOT / 2.0 - 1.0 + grow, color);
                }
                None => {
                    ui.painter()
                        .circle_filled(center, DOT / 2.0 - 1.0 + grow, look.sunken);
                    icon(ui, at.shrink(6.0), "close", look.quiet);
                }
            }
            if chosen {
                ui.painter()
                    .circle_stroke(center, DOT / 2.0 + 2.0, Stroke::new(2.0, look.accent));
            }
            if response.has_focus() {
                focus_ring(ui, look, at, CornerRadius::same(11));
            }
            if response.on_hover_text(name).clicked() {
                hex.clone_into(&mut self.color);
            }
        }
    }
}

/// A button across the popover. Says whether it was pressed.
fn button(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    text: &str,
    fill: Color32,
    ink: Color32,
    enabled: bool,
) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(at, Id::unique(("brujula-space-button", text)), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let radius = CornerRadius::same(10);
    let strength = if enabled { 1.0 } else { 0.4 };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(at, radius, fill.gamma_multiply(strength));
    }
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        text,
        look.medium(13.0),
        ink.gamma_multiply(strength),
    );
    enabled && response.clicked()
}

#[cfg(test)]
mod tests;

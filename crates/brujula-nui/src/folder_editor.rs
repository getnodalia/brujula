// SPDX-License-Identifier: GPL-3.0-or-later
//! The name of a folder of tabs and, for one that gathers tabs on its own, the rule it goes
//! by; in a popover of the sidebar.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Rect, Role, Sense, Stroke, Ui, Vec2,
    WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::focus_ring;
use crate::space_editor::button;

const MARGIN: f32 = 12.0;
const GAP: f32 = 10.0;
const WIDTH: f32 = 284.0;
const FIELD: f32 = 34.0;
const CHOICE: f32 = 28.0;
const HINT: f32 = 34.0;
const BUTTON: f32 = 32.0;
/// The longest name of a folder, and the longest rule.
const NAME: usize = 24;
const RULE: usize = 60;

/// The kinds of folder, as they are kept and as they are read.
const KINDS: [(&str, &str); 3] = [
    ("manual", "Manual: tú pones las pestañas"),
    ("site", "Inteligente: por sitio"),
    ("text", "Inteligente: por texto"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Save {
        name: String,
        /// `manual`, `site` or `text`.
        kind: &'static str,
        rule: String,
    },
    Edit(Edit),
    /// The rule came or went: the popover has another size.
    Resized,
    Close,
}

pub struct FolderEditor {
    name: String,
    kind: usize,
    rule: String,
    /// It is being made rather than changed.
    new: bool,
    fresh: bool,
}

impl FolderEditor {
    /// Edits a folder that is this now, or makes one.
    pub fn new(name: &str, kind: &str, rule: &str, new: bool) -> Self {
        Self {
            name: name.to_owned(),
            kind: KINDS.iter().position(|(k, _)| *k == kind).unwrap_or(0),
            rule: rule.to_owned(),
            new,
            fresh: true,
        }
    }

    pub fn size(&self) -> Vec2 {
        let rule = if self.kind == 0 { 0.0 } else { FIELD + GAP };
        let choices = CHOICE * KINDS.len() as f32;
        vec2(
            WIDTH,
            2.0 * MARGIN + FIELD + GAP + choices + GAP + rule + HINT + GAP + BUTTON,
        )
    }

    fn save(&self) -> Outcome {
        Outcome::Save {
            name: self.name.clone(),
            kind: KINDS[self.kind].0,
            rule: self.rule.clone(),
        }
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        if field::escape(ui) {
            return Some(Outcome::Close);
        }
        let area = ui.max_rect().shrink(MARGIN);
        let row = |top: f32, height: f32| {
            Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height))
        };
        let id = Id::unique("brujula-folder-name");
        let name = field::Boxed {
            id,
            name: "Nombre de la carpeta",
            hint: "Nombre de la carpeta",
            limit: NAME,
        };
        let response = name.show(ui, look, row(area.top(), FIELD), &mut self.name);
        if self.fresh {
            self.fresh = false;
            field::focus_all(ui, &response, id, &self.name);
        }
        let mut outcome = field::menu(&response).map(Outcome::Edit);
        // A field gives the keyboard up on Enter: that saves.
        let mut entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        let mut top = area.top() + FIELD + GAP;
        for (at, (_, label)) in KINDS.iter().enumerate() {
            if choice(ui, look, row(top, CHOICE), label, self.kind == at) && self.kind != at {
                let showed = self.kind != 0;
                self.kind = at;
                if showed != (at != 0) {
                    outcome = Some(Outcome::Resized);
                }
                ui.ctx().request_repaint();
            }
            top += CHOICE;
        }
        top += GAP;
        if self.kind != 0 {
            let rule = field::Boxed {
                id: Id::unique("brujula-folder-rule"),
                name: "Regla",
                hint: if self.kind == 1 {
                    "github.com"
                } else {
                    "receta, factura…"
                },
                limit: RULE,
            };
            let response = rule.show(ui, look, row(top, FIELD), &mut self.rule);
            outcome = field::menu(&response).map(Outcome::Edit).or(outcome);
            entered |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            top += FIELD + GAP;
        }
        let hint = row(top, HINT);
        let galley = ui.painter().layout(
            "Una carpeta inteligente recoge sola las pestañas que coinciden.".to_owned(),
            look.regular(12.0),
            look.faint,
            hint.width(),
        );
        ui.painter().galley(hint.min, galley, look.faint);
        top += HINT + GAP;
        let text = if self.new { "Crear" } else { "Guardar" };
        if button(
            ui,
            look,
            row(top, BUTTON),
            text,
            look.accent,
            Color32::WHITE,
            true,
        ) || entered
        {
            outcome = Some(self.save());
        }
        outcome
    }
}

/// One of the kinds, with its round mark. Says whether it was chosen.
fn choice(ui: &mut Ui, look: &Look, at: Rect, label: &str, on: bool) -> bool {
    let response = ui.interact(
        at,
        Id::unique(("brujula-folder-kind", label)),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    let radius = CornerRadius::same(8);
    if response.hovered() {
        ui.painter().rect_filled(at, radius, look.hover);
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    let mark = pos2(at.left() + 12.0, at.center().y);
    let ring = if on { look.accent } else { look.faint };
    ui.painter()
        .circle_stroke(mark, 6.0, Stroke::new(1.5, ring));
    if on {
        ui.painter().circle_filled(mark, 3.0, look.accent);
    }
    ui.painter().text(
        pos2(at.left() + 26.0, at.center().y),
        Align2::LEFT_CENTER,
        label,
        look.regular(13.0),
        look.ink,
    );
    response.clicked()
}

#[cfg(test)]
mod tests;

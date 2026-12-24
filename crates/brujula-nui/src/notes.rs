// SPDX-License-Identifier: GPL-3.0-or-later
//! The notepad of a space, in the popover of its button.

use egui::{
    pos2, vec2, CornerRadius, Frame, Id, Key, Modifiers, Rect, Role, ScrollArea, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::line;

/// The size of the whole popover.
pub const SIZE: Vec2 = vec2(324.0, 336.0);
const MARGIN: f32 = 12.0;
const HEAD: f32 = 26.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// What is written now.
    Changed(String),
    Edit(Edit),
    Close,
}

#[derive(Default)]
pub struct Notes {
    text: String,
    fresh: bool,
}

impl Notes {
    /// Starts with `text`, and the keyboard in it.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            fresh: true,
        }
    }

    /// Draws over the whole of `ui` and says what the person did. `title` names the space.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look, title: &str) -> Option<Outcome> {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            return Some(Outcome::Close);
        }
        let area = ui.max_rect().shrink(MARGIN);
        line(
            ui,
            pos2(area.left() + 2.0, area.top() + HEAD / 2.0 - 3.0),
            (area.width() - 4.0).max(0.0),
            title,
            look.strong(13.5),
            look.ink,
        );
        let well = Rect::from_min_max(pos2(area.left(), area.top() + HEAD), area.max);
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(well, radius, look.sunken);
        let inner = well.shrink2(vec2(10.0, 8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
        child.set_clip_rect(well.intersect(ui.clip_rect()));
        let id = Id::unique("brujula-notes-text");
        let text = &mut self.text;
        let response = ScrollArea::vertical()
            .id_salt("brujula-notes")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let rows = (inner.height() / ui.fonts_mut(|f| f.row_height(&look.regular(13.0))))
                    .floor() as usize;
                let edit = TextEdit::multiline(text)
                    .id(id)
                    .frame(Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(look.regular(13.0))
                    .text_color(look.ink)
                    .desired_width(inner.width())
                    .desired_rows(rows.max(1))
                    // Tab writes a tab, as in any notepad.
                    .lock_focus(true);
                field::keeping_selection(ui, id, |ui| ui.add(edit))
            })
            .inner;
        response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, title));
        if response.has_focus() {
            ui.painter().rect_stroke(
                well,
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
        let edit = field::menu(&response);
        if response.changed() {
            return Some(Outcome::Changed(self.text.clone()));
        }
        edit.map(Outcome::Edit)
    }
}

#[cfg(test)]
mod tests;

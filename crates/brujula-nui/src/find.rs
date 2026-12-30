// SPDX-License-Identifier: GPL-3.0-or-later
//! Find in page: what to look for, how many times it is there, and the arrows. The browser
//! searches and says how it went.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Response, Role,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo,
};

use crate::field;
use crate::look::Look;
use crate::sidebar::{focus_ring, icon};
use crate::tabbar::Tip;

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 34.0;
const BUTTON: f32 = 30.0;
const COUNT: f32 = 96.0;
/// The longest thing looked for.
const LONGEST: usize = 300;

/// The size of the whole bar, without the margins the browser paints around it.
pub fn size() -> Vec2 {
    vec2(WIDTH, HEIGHT)
}

/// How many matches were found, as it is read; `most` is where counting stops.
pub fn counted(matches: u32, most: u32) -> String {
    match matches {
        0 => "Sin resultados".to_owned(),
        1 => "1 resultado".to_owned(),
        n if n >= most => format!("más de {most}"),
        n => format!("{n} resultados"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// What is looked for changed; it may be empty.
    Search(String),
    Next,
    Previous,
    Close,
    /// The right button was pressed on the field: its menu goes here.
    Menu(Pos2),
}

#[derive(Default)]
pub struct Find {
    text: String,
    /// The count, as it is read.
    count: String,
    missing: bool,
    /// The bar has just been asked for: the field takes the keyboard with all of it selected.
    fresh: bool,
    /// What the button under the pointer does, for the window to show: there is no room here.
    tip: Option<Tip>,
}

impl Find {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The bar was asked for again.
    pub fn open(&mut self) {
        self.fresh = true;
    }

    /// What to say about the button under the pointer.
    pub fn tip(&self) -> Option<&Tip> {
        self.tip.as_ref()
    }

    /// How the search went; `None` when nothing is being looked for.
    pub fn found(&mut self, matches: Option<(u32, u32)>) {
        self.missing = matches!(matches, Some((0, _)));
        self.count = matches.map_or_else(String::new, |(n, most)| counted(n, most));
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        let (escape, back, on) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::SHIFT, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        if escape {
            return Some(Outcome::Close);
        }
        let area = ui.max_rect();
        let middle = area.center().y;
        let square = |right: f32| {
            Rect::from_min_size(
                pos2(right - BUTTON, middle - BUTTON / 2.0),
                vec2(BUTTON, BUTTON),
            )
        };
        let close = square(area.right());
        let next = square(close.left() - 2.0);
        let previous = square(next.left() - 2.0);
        let well = Rect::from_min_max(
            area.left_top(),
            pos2(previous.left() - COUNT - 8.0, area.bottom()),
        );
        let mut outcome = self.field(ui, look, well);
        ui.painter().text(
            pos2(previous.left() - 6.0, middle),
            Align2::RIGHT_CENTER,
            &self.count,
            look.regular(12.0),
            if self.missing {
                Color32::from_rgb(229, 72, 77)
            } else {
                look.quiet
            },
        );
        if !self.count.is_empty() {
            let at = Rect::from_min_max(pos2(well.right(), area.top()), previous.left_bottom());
            let count = self.count.clone();
            ui.interact(at, Id::unique("brujula-find-count"), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, &count));
        }
        self.tip = None;
        let mut pressed = |ui: &mut Ui, at: Rect, name: &str, tip: &str, what: Outcome| {
            let response = button(ui, look, at, name, tip);
            self.tip = Tip::over(&response, tip).or(self.tip.take());
            if response.clicked() {
                outcome = Some(what);
            }
        };
        pressed(
            ui,
            previous,
            "chevron-up",
            "Anterior (Mayús+Intro)",
            Outcome::Previous,
        );
        pressed(ui, next, "chevron-down", "Siguiente (Intro)", Outcome::Next);
        pressed(ui, close, "close", "Cerrar (Esc)", Outcome::Close);
        if (back || on) && !self.text.is_empty() {
            outcome = Some(if back {
                Outcome::Previous
            } else {
                Outcome::Next
            });
        }
        outcome
    }

    fn field(&mut self, ui: &mut Ui, look: &Look, well: Rect) -> Option<Outcome> {
        let id = Id::unique("brujula-find-field");
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(well, radius, look.sunken);
        let glass =
            Rect::from_center_size(pos2(well.left() + 16.0, well.center().y), vec2(13.0, 13.0));
        icon(ui, glass, "search", look.faint);
        let clear =
            Rect::from_center_size(pos2(well.right() - 14.0, well.center().y), vec2(22.0, 22.0));
        let inner = Rect::from_min_max(
            pos2(glass.right() + 8.0, well.top()),
            pos2(clear.left() - 4.0, well.bottom()),
        );
        let before = self.text.clone();
        let edit = TextEdit::singleline(&mut self.text)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(look.regular(13.5))
            .text_color(look.ink)
            .hint_text(
                egui::RichText::new("Buscar en la página")
                    .font(look.regular(13.5))
                    .color(look.faint),
            )
            .char_limit(LONGEST)
            .desired_width(inner.width())
            .align(Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = field::keeping_selection(ui, id, |ui| ui.put(inner, edit));
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Buscar en la página"));
        if response.has_focus() || self.missing {
            let color = if self.missing {
                Color32::from_rgb(229, 72, 77)
            } else {
                look.accent
            };
            ui.painter()
                .rect_stroke(well, radius, Stroke::new(1.5, color), StrokeKind::Inside);
        }
        if self.fresh {
            self.fresh = false;
            field::focus_all(ui, &response, id, &self.text);
        }
        if !self.text.is_empty() && button(ui, look, clear, "close", "Borrar").clicked() {
            self.text.clear();
            response.request_focus();
        }
        if response.secondary_clicked() {
            response.request_focus();
            return Some(Outcome::Menu(
                response.interact_pointer_pos().unwrap_or(well.center()),
            ));
        }
        (self.text != before).then(|| Outcome::Search(self.text.clone()))
    }
}

fn button(ui: &mut Ui, look: &Look, at: Rect, name: &str, tip: &str) -> Response {
    let response = ui.interact(at, Id::unique(("brujula-find", tip)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    let radius = CornerRadius::same(15);
    if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    let size = if at.width() < BUTTON { 9.0 } else { 13.0 };
    icon(
        ui,
        Rect::from_center_size(at.center(), vec2(size, size)),
        name,
        look.ink,
    );
    response
}

#[cfg(test)]
mod tests;

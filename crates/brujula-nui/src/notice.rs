// SPDX-License-Identifier: GPL-3.0-or-later
//! Short notices: the one that rises over the foot of the page, with its buttons, and what a tab
//! of the protected video player says while it starts or when it cannot.
//!
//! The browser makes room for them before they are on screen, so both can say how big they are.

use egui::epaint::text::LayoutJob;
use egui::{pos2, vec2, Align, Color32, CornerRadius, Id, Rect, Role, Sense, Ui, Vec2, WidgetInfo};

use crate::card::{button, text_width, words};
use crate::look::Look;
use crate::sidebar::{icon, spinner};
use crate::spotlight::icon_name;
use crate::tabbar::Tip;

const ICON: f32 = 18.0;
const BUTTON: f32 = 32.0;
const GAP: f32 = 10.0;
const BETWEEN: f32 = 6.0;
/// How wide the words of a notice go before they take another line.
const WORDS: f32 = 420.0;
const LEAST_WORDS: f32 = 120.0;
/// The same for the state of the player.
const STATE_WORDS: f32 = 360.0;
const SPINNER: f32 = 24.0;
const BETWEEN_PARTS: f32 = 14.0;

/// What the notice over the foot of the page says.
#[derive(Debug, Clone, Default)]
pub struct Notice {
    /// An icon, by the name the browser calls it in GTK's theme.
    pub icon: String,
    pub text: String,
    /// The buttons, and whether each is the main one.
    pub actions: Vec<(String, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The button at this place.
    Action(usize),
    Close,
}

/// A context that is never shown, to lay words out before their area is on screen.
pub struct Ruler(egui::Context);

impl Ruler {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::look::fonts());
        Self(ctx)
    }

    pub(crate) fn pass(&self, mut measure: impl FnMut(&Ui)) {
        let mut drawn = self.0.run_ui(egui::RawInput::default(), |ui| measure(ui));
        // Nothing of this pass goes to a screen.
        drawn.textures_delta.clear();
    }
}

impl Default for Ruler {
    fn default() -> Self {
        Self::new()
    }
}

fn button_width(ui: &Ui, look: &Look, text: &str) -> f32 {
    text_width(ui, look, text) + 24.0
}

/// Everything of the notice but its words, side by side.
fn around(ui: &Ui, look: &Look, notice: &Notice) -> f32 {
    let actions: f32 = notice
        .actions
        .iter()
        .map(|(label, _)| button_width(ui, look, label) + BETWEEN)
        .sum();
    ICON + GAP + GAP + actions + BUTTON
}

fn said(ui: &Ui, look: &Look, text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout(text.to_owned(), look.regular(13.5), look.ink, width)
}

impl Notice {
    /// How big the notice is with `room` to the sides.
    pub fn size(&self, ruler: &Ruler, look: &Look, room: f32) -> Vec2 {
        let mut size = Vec2::ZERO;
        ruler.pass(|ui| {
            let around = around(ui, look, self);
            let wrap = (room - around).clamp(LEAST_WORDS, WORDS);
            let words = said(ui, look, &self.text, wrap).size();
            size = vec2(around + words.x.ceil(), words.y.ceil().max(BUTTON));
        });
        size
    }

    /// Draws over the whole of `ui` and says what the person did; `tip` is left with what to say
    /// about the button under the pointer.
    pub fn ui(&self, ui: &mut Ui, look: &Look, tip: &mut Option<Tip>) -> Option<Outcome> {
        let area = ui.max_rect();
        let middle = area.center().y;
        let at = Rect::from_center_size(pos2(area.left() + ICON / 2.0, middle), vec2(ICON, ICON));
        icon(ui, at, icon_name(&self.icon), look.accent);

        let around = around(ui, look, self);
        let wrap = (area.width() - around).max(LEAST_WORDS);
        // A point over what was measured, so rounding never adds a line.
        let galley = said(ui, look, &self.text, wrap + 1.0);
        let left = pos2(area.left() + ICON + GAP, middle - galley.size().y / 2.0);
        let shown = Rect::from_min_size(left, galley.size());
        ui.painter().galley(left, galley, look.ink);
        ui.interact(shown, Id::unique("brujula-notice"), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, &self.text));

        let mut outcome = None;
        let close = Rect::from_center_size(
            pos2(area.right() - BUTTON / 2.0, middle),
            vec2(BUTTON, BUTTON),
        );
        let mut right = close.left() - BETWEEN;
        let mut places = Vec::with_capacity(self.actions.len());
        for (label, _) in self.actions.iter().rev() {
            let width = button_width(ui, look, label);
            places.push(Rect::from_min_size(
                pos2(right - width, middle - BUTTON / 2.0),
                vec2(width, BUTTON),
            ));
            right -= width + BETWEEN;
        }
        // In reading order, which is also the order the keyboard goes.
        for (place, ((label, main), at)) in self
            .actions
            .iter()
            .zip(places.into_iter().rev())
            .enumerate()
        {
            if pill(ui, look, at, label, *main) {
                outcome = Some(Outcome::Action(place));
            }
        }
        let name = "Cerrar";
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
}

/// A button with words; the main one is filled with the accent. Says whether it was pressed.
fn pill(ui: &mut Ui, look: &Look, at: Rect, label: &str, main: bool) -> bool {
    let round = CornerRadius::same((at.height() / 2.0) as u8);
    if main {
        ui.painter().rect_filled(at, round, look.accent);
    }
    let pressed = button(ui, look, at, label).clicked();
    if main {
        ui.painter().text(
            at.center(),
            egui::Align2::CENTER_CENTER,
            label,
            look.medium(13.5),
            Color32::WHITE,
        );
    } else {
        words(ui, look, at, label);
    }
    pressed
}

/// What the player says in the place of the page.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub text: String,
    /// It is still starting: the arc turns.
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Retry,
    /// Show the page in Brújula's own engine.
    Leave,
}

const RETRY: &str = "Reintentar";
const LEAVE: &str = "Ver la página normal";

fn centred(ui: &Ui, look: &Look, text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), look.regular(13.5), look.ink, width);
    job.halign = Align::Center;
    ui.painter().layout_job(job)
}

impl State {
    /// The buttons are there once it has stopped starting.
    fn buttons(&self, ui: &Ui, look: &Look) -> Option<(f32, f32)> {
        (!self.busy).then(|| (button_width(ui, look, RETRY), button_width(ui, look, LEAVE)))
    }

    /// How big it is with `room` to the sides.
    pub fn size(&self, ruler: &Ruler, look: &Look, room: f32) -> Vec2 {
        let mut size = Vec2::ZERO;
        ruler.pass(|ui| {
            let wrap = room.clamp(LEAST_WORDS, STATE_WORDS);
            let words = centred(ui, look, &self.text, wrap).size();
            // Centred words round to a whole pixel on each side: without the air the last
            // letter is cut.
            size = vec2(words.x.ceil() + 4.0, words.y.ceil());
            if self.busy {
                size.y += SPINNER + BETWEEN_PARTS;
                size.x = size.x.max(SPINNER);
            }
            if let Some((retry, leave)) = self.buttons(ui, look) {
                size.y += BETWEEN_PARTS + BUTTON;
                size.x = size.x.max(retry + GAP + leave);
            }
        });
        size
    }

    /// Draws over the whole of `ui` and says what the person picked.
    pub fn ui(&self, ui: &mut Ui, look: &Look) -> Option<Choice> {
        let area = ui.max_rect();
        let middle = area.center().x;
        let mut top = area.top();
        if self.busy {
            let at =
                Rect::from_center_size(pos2(middle, top + SPINNER / 2.0), vec2(SPINNER, SPINNER));
            spinner(ui, look, at);
            top += SPINNER + BETWEEN_PARTS;
        }
        let galley = centred(ui, look, &self.text, area.width() + 1.0);
        let height = galley.size().y;
        ui.painter().galley(pos2(middle, top), galley, look.ink);
        let shown = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height));
        ui.interact(shown, Id::unique("brujula-state"), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, &self.text));

        let (retry, leave) = self.buttons(ui, look)?;
        let top = area.bottom() - BUTTON;
        let left = middle - (retry + GAP + leave) / 2.0;
        let at = Rect::from_min_size(pos2(left, top), vec2(retry, BUTTON));
        let mut choice = None;
        if pill(ui, look, at, RETRY, true) {
            choice = Some(Choice::Retry);
        }
        let at = Rect::from_min_size(pos2(left + retry + GAP, top), vec2(leave, BUTTON));
        ui.painter()
            .rect_filled(at, CornerRadius::same((BUTTON / 2.0) as u8), look.sunken);
        if pill(ui, look, at, LEAVE, false) {
            choice = Some(Choice::Leave);
        }
        choice
    }
}

#[cfg(test)]
mod tests;

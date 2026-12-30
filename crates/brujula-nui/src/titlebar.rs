// SPDX-License-Identifier: GPL-3.0-or-later
//! The title bar of a window with a single site in it, a web app: back, forward and reload, the
//! title and the window's own buttons. Dragging its empty parts moves the window.

use egui::{pos2, vec2, Rect, Ui};

use crate::floating;
use crate::look::Look;
use crate::tabbar::Tip;
use crate::top;

/// The height of the bar.
pub const HEIGHT: f32 = 46.0;
const BUTTON: f32 = 28.0;
const BETWEEN: f32 = 6.0;
const EDGE: f32 = 10.0;

/// What the bar shows.
#[derive(Debug, Clone, Default)]
pub struct Model {
    /// The window's title.
    pub title: String,
    pub back: bool,
    pub forward: bool,
    /// The page is loading: reload stops it.
    pub loading: bool,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Back,
    Forward,
    Reload,
    /// What any title bar of the browser does with its window.
    Window(floating::Outcome),
}

/// Draws over the whole of `ui` and says what the person did; `tip` is left with what to say
/// about the button under the pointer.
pub fn ui(ui: &mut Ui, look: &Look, model: &Model, tip: &mut Option<Tip>) -> Option<Outcome> {
    let area = ui.max_rect();
    let mut outcome = floating::drag(ui, area).map(Outcome::Window);
    let reload = if model.loading {
        ("Detener (Ctrl+R)", "stop")
    } else {
        ("Recargar (Ctrl+R)", "refresh")
    };
    let off = look.ink.lerp_to_gamma(look.raised, 0.55);
    let mut left = area.left() + EDGE - BETWEEN;
    *tip = None;
    for (key, (name, glyph), enabled, then) in [
        (
            "back",
            ("Atrás (Alt+←)", "arrow-left"),
            model.back,
            Outcome::Back,
        ),
        (
            "forward",
            ("Adelante (Alt+→)", "arrow-right"),
            model.forward,
            Outcome::Forward,
        ),
        ("reload", reload, true, Outcome::Reload),
    ] {
        let at = Rect::from_min_size(
            pos2(left + BETWEEN, area.center().y - BUTTON / 2.0),
            vec2(BUTTON, BUTTON),
        );
        let ink = if enabled { look.ink } else { off };
        let response = top::quiet_button(ui, look, at, key, name, glyph, ink, enabled);
        *tip = tip.take().or_else(|| Tip::over(&response, name));
        if response.clicked() {
            outcome = Some(then);
        }
        left = at.right();
    }
    floating::end(ui, look, area, left, &model.title, model.maximized)
        .map(Outcome::Window)
        .or(outcome)
}

#[cfg(test)]
mod tests;

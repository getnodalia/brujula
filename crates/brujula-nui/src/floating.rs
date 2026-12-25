// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar that drops from the top edge of the page: the sidebar's button, what the page offers
//! and the window's own buttons. It is a title bar too, so dragging it moves the window.

use egui::{
    pos2, vec2, Color32, CornerRadius, Id, PointerButton, Rect, Role, Sense, Ui, WidgetInfo,
};
use nodalia_theme::icons::{self, Style};

use crate::look::Look;
use crate::sidebar::{focus_ring, line};
use crate::top::{self, Switch};

/// The height of the bar.
pub const HEIGHT: f32 = 48.0;
/// The side of the two buttons at the left.
const BUTTON: f32 = 24.0;
/// The window's buttons are circles of this diameter, this far apart.
pub(crate) const ROUND: f32 = 28.0;
pub(crate) const BETWEEN: f32 = 4.0;
const EDGE: f32 = 10.0;

/// What the bar shows.
#[derive(Default)]
pub struct Model {
    /// The window's title.
    pub title: String,
    /// The sidebar is pinned open.
    pub sidebar: bool,
    /// Adding an extension or installing a web app, where the page allows it.
    pub page: Option<Switch>,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    ToggleSidebar,
    PageAction,
    Minimize,
    Maximize,
    Close,
    MoveWindow,
    TitleDoubleClick,
    TitleMiddleClick,
    TitleRightClick,
}

/// The fill and the glyph of a window button under the pointer.
fn tint(look: &Look, outcome: Outcome) -> (Color32, Color32) {
    let rgb = Color32::from_rgb;
    match (outcome, look.dark) {
        (Outcome::Minimize, false) => (rgb(0xfb, 0xef, 0xd0), rgb(0x7a, 0x4f, 0x00)),
        (Outcome::Minimize, true) => (rgb(0x33, 0x24, 0x0a), rgb(0xf2, 0xc1, 0x4e)),
        (Outcome::Maximize, false) => (rgb(0xd8, 0xf6, 0xf7), rgb(0x08, 0x67, 0x70)),
        (Outcome::Maximize, true) => (rgb(0x08, 0x3a, 0x40), rgb(0x2c, 0xc5, 0xd3)),
        _ => (rgb(0xff, 0x5c, 0x4d), Color32::WHITE),
    }
}

/// One of the window's buttons.
pub(crate) fn round(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    (name, glyph): (&str, &str),
    outcome: Outcome,
) -> Option<Outcome> {
    // They take the drag too, or a press that moves on one would drag the window.
    let response = ui.interact(
        at,
        Id::unique("brujula-window").with(glyph),
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let (mut fill, mut ink) = if response.hovered() {
        tint(look, outcome)
    } else {
        (look.sunken, look.quiet)
    };
    if response.is_pointer_button_down_on() {
        fill = fill.lerp_to_gamma(Color32::BLACK, 0.1);
        ink = ink.lerp_to_gamma(Color32::BLACK, 0.1);
    }
    ui.painter()
        .circle_filled(at.center(), at.width() / 2.0, fill);
    if let Some(icon) = icons::get(glyph) {
        let square = Rect::from_center_size(at.center(), vec2(24.0, 24.0));
        icons::paint(ui.painter(), square, icon, Style::bold(ink));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, CornerRadius::same(14));
    }
    // No tooltip, as GTK gives these none: in a bar this low it would cover them.
    response.clicked().then_some(outcome)
}

/// Draws over the whole of `ui` and says what the person did.
pub fn ui(ui: &mut Ui, look: &Look, model: &Model) -> Option<Outcome> {
    let area = ui.max_rect();
    let y = area.center().y;
    let mut outcome = drag(ui, area);

    let at = |x: f32, side: f32| Rect::from_center_size(pos2(x, y), vec2(side, side));
    let side = at(area.left() + 37.0, BUTTON);
    let ink = if model.sidebar { look.accent } else { look.ink };
    let tip = "Barra lateral (Ctrl+B)";
    if top::switch(
        ui,
        look,
        side,
        "sidebar",
        tip,
        "sidebar",
        ink,
        model.sidebar,
    )
    .clicked()
    {
        outcome = Some(Outcome::ToggleSidebar);
    }
    let mut left = side.right();
    if let Some(page) = &model.page {
        let spot = at(left + 10.0 + BUTTON / 2.0, BUTTON);
        let ink = if page.on { look.accent } else { look.ink };
        if top::button(ui, look, spot, "page", &page.tip, page.icon, ink, true).clicked() {
            outcome = Some(Outcome::PageAction);
        }
        left = spot.right();
    }

    end(ui, look, area, left, &model.title, model.maximized).or(outcome)
}

/// What the empty parts of a title bar do with the pointer. Call it before adding the buttons of
/// the bar, so that they are pressed first. It is not reached with the Tab key.
pub(crate) fn drag(ui: &mut Ui, area: Rect) -> Option<Outcome> {
    let title = ui.interact(
        area,
        Id::unique("brujula-floating-title"),
        Sense::CLICK | Sense::DRAG,
    );
    let mut outcome = None;
    if title.drag_started_by(PointerButton::Primary) {
        outcome = Some(Outcome::MoveWindow);
    }
    if title.double_clicked() {
        outcome = Some(Outcome::TitleDoubleClick);
    }
    if title.middle_clicked() {
        outcome = Some(Outcome::TitleMiddleClick);
    }
    if title.secondary_clicked() {
        outcome = Some(Outcome::TitleRightClick);
    }
    outcome
}

/// The end of a title bar: the window's buttons and, in the middle, `title`, which gives way to
/// whichever side takes more. `left` is where what is at the start of the bar ends.
pub(crate) fn end(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    left: f32,
    title: &str,
    maximized: bool,
) -> Option<Outcome> {
    let y = area.center().y;
    let step = |i: f32| area.right() - EDGE - ROUND / 2.0 - i * (ROUND + BETWEEN);
    let at = |x: f32| Rect::from_center_size(pos2(x, y), vec2(ROUND, ROUND));
    let middle = if maximized {
        ("Restaurar", "window-restore")
    } else {
        ("Maximizar", "window-maximize")
    };
    let mut outcome = None;
    for (i, what, then) in [
        (2.0, ("Minimizar", "window-minimize"), Outcome::Minimize),
        (1.0, middle, Outcome::Maximize),
        (0.0, ("Cerrar", "window-close"), Outcome::Close),
    ] {
        outcome = round(ui, look, at(step(i)), what, then).or(outcome);
    }

    let taken = (left - area.left()).max(area.right() - step(2.0) + ROUND / 2.0) + 12.0;
    let room = (area.width() - 2.0 * taken).max(0.0);
    if room > 0.0 {
        let font = look.strong(13.0);
        let ink = look.ink;
        let width = ui
            .painter()
            .layout_no_wrap(title.to_owned(), font.clone(), ink)
            .size()
            .x
            .min(room);
        let from = pos2(area.center().x - width / 2.0, y);
        line(ui, from, width + 1.0, title, font, ink);
    }
    outcome
}

#[cfg(test)]
mod tests;

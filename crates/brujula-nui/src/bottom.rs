// SPDX-License-Identifier: GPL-3.0-or-later
//! The bottom of the sidebar: the spaces and what belongs to the window (notes, library,
//! assistant and downloads). One row, or the spaces over the buttons when both do not fit.

use std::collections::HashMap;

use egui::scroll_area::ScrollBarVisibility;
use egui::style::ScrollAnimation;
use egui::{
    pos2, vec2, Color32, CornerRadius, Id, Painter, Rect, Response, Role, ScrollArea, Sense, Ui,
    UiBuilder, WidgetInfo,
};
use nodalia_theme::icons::{self, Icon, Style};

use crate::look::{accent, Look};
use crate::sidebar::{focus_ring, icon, Outcome, MARGIN};

const GAP: f32 = 4.0;
/// A space and the button that adds one.
const SPACE: egui::Vec2 = vec2(38.0, 30.0);
/// The row of the buttons with the line over it, and what the spaces add on a row of their own.
const ACTIONS: f32 = 41.0;
const OWN_ROW: f32 = 34.0;
const BADGE: f32 = 28.0;

/// One space.
pub struct Space {
    pub id: u32,
    pub name: String,
    /// The id of its icon in Brújula's set.
    pub icon: String,
    pub current: bool,
}

/// What the bottom shows.
#[derive(Default)]
pub struct Bottom {
    pub spaces: Vec<Space>,
    /// A private window says so.
    pub private: bool,
    /// The assistant is on.
    pub assistant: bool,
    /// The library is open.
    pub library: bool,
}

/// Where things were drawn, to open popovers on them.
#[derive(Default)]
pub(crate) struct Places {
    pub spaces: HashMap<u32, Rect>,
    pub downloads: Option<Rect>,
    /// The part of the bar of spaces that is on screen.
    bar: Option<Rect>,
    /// The space that was in front in the last frame, to bring a new one into view.
    front: Option<u32>,
}

impl Places {
    /// Where the button of a space was drawn, once it is all on screen.
    pub fn space(&self, id: u32) -> Option<Rect> {
        let at = *self.spaces.get(&id)?;
        let bar = self.bar?.expand(0.5);
        bar.contains_rect(at).then_some(at)
    }
}

#[derive(Clone, Copy)]
struct Action {
    name: &'static str,
    said: &'static str,
    width: f32,
    on: bool,
}

fn actions(bottom: &Bottom) -> Vec<Action> {
    let action = |name, said, width, on| Action {
        name,
        said,
        width,
        on,
    };
    let mut all = vec![
        action("file-text", "Notas de este espacio", 30.0, false),
        action("history", "Biblioteca (Ctrl+H)", 30.0, bottom.library),
    ];
    if bottom.assistant {
        all.push(action(
            "sparkle",
            "Asistente de IA (Ctrl+Mayús+A)",
            30.0,
            false,
        ));
    }
    all.push(action("import", "Descargas", 38.0, false));
    all
}

fn spaces_width(bottom: &Bottom) -> f32 {
    let buttons = bottom.spaces.len() as f32 + 1.0;
    buttons * SPACE.x + (buttons - 1.0) * GAP
}

/// Whether the spaces need a row of their own in a sidebar this wide.
fn two_rows(width: f32, bottom: &Bottom) -> bool {
    let badge = if bottom.private { BADGE + GAP } else { 0.0 };
    let buttons: f32 = actions(bottom).iter().map(|a| a.width + GAP).sum();
    spaces_width(bottom) + buttons + badge > width - 2.0 * MARGIN
}

/// The height the bottom takes in a sidebar `width` points wide.
pub fn height(width: f32, bottom: &Bottom) -> f32 {
    if two_rows(width, bottom) {
        ACTIONS + OWN_ROW
    } else {
        ACTIONS
    }
}

/// Draws the bottom at the end of `area` and says what the person did.
pub(crate) fn ui(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    bottom: &Bottom,
    places: &mut Places,
) -> Option<Outcome> {
    let left = area.left() + MARGIN;
    let right = area.right() - MARGIN;
    let y = area.bottom() - 16.0;
    ui.painter().hline(
        left..=right,
        area.bottom() - 36.5,
        egui::Stroke::new(1.0, look.ink.gamma_multiply(0.07)),
    );
    let actions = actions(bottom);
    let own_row = two_rows(area.width(), bottom);
    let mut outcome = None;
    let mut buttons = Vec::with_capacity(actions.len());
    let (badge, spaces) = if own_row {
        // The buttons share the row between them.
        let count = actions.len() + usize::from(bottom.private);
        let cell = (right - left - GAP * (count as f32 - 1.0)) / count as f32;
        let at = |i: usize| {
            let x = left + i as f32 * (cell + GAP) + cell / 2.0;
            Rect::from_center_size(pos2(x, y), vec2(cell, 28.0))
        };
        let badge = bottom.private.then(|| at(0));
        let first = usize::from(bottom.private);
        buttons.extend((0..actions.len()).map(|i| at(first + i)));
        let spaces = Rect::from_center_size(
            pos2(area.center().x, area.bottom() - 56.0),
            vec2(right - left, SPACE.y),
        );
        (badge, spaces)
    } else {
        // The buttons at the end, the spaces in what is left.
        let mut end = right;
        for action in actions.iter().rev() {
            let at = Rect::from_min_max(pos2(end - action.width, y - 14.0), pos2(end, y + 14.0));
            buttons.push(at);
            end = at.left() - GAP;
        }
        buttons.reverse();
        let badge = bottom
            .private
            .then(|| Rect::from_min_size(pos2(left, y - 14.0), vec2(BADGE, 28.0)));
        let start = badge.map_or(left, |b| b.right() + GAP);
        let spaces = Rect::from_min_max(pos2(start, y - 15.0), pos2(end.max(start), y + 15.0));
        (badge, spaces)
    };
    if let Some(at) = badge {
        private_badge(ui, look, at);
    }
    outcome = space_bar(ui, look, spaces, bottom, places).or(outcome);
    for (action, at) in actions.iter().zip(buttons) {
        let response = button(ui, look, at, action);
        if action.name == "import" {
            places.downloads = Some(at);
        }
        if response.clicked() {
            outcome = Some(match action.name {
                "file-text" => Outcome::Notes(at),
                "history" => Outcome::Library,
                "sparkle" => Outcome::Assistant,
                _ => Outcome::Downloads(at),
            });
        }
    }
    outcome
}

fn private_badge(ui: &mut Ui, look: &Look, at: Rect) {
    let said = "Ventana privada: no guarda historial, cookies ni pestañas";
    let response = ui.interact(at, Id::unique("brujula-private"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    let violet = Color32::from_rgb(0x7a, 0x5a, 0xf8);
    ui.painter()
        .rect_filled(at, CornerRadius::same(9), violet.gamma_multiply(0.28));
    icon(
        ui,
        Rect::from_center_size(at.center(), vec2(16.0, 16.0)),
        "eye-off",
        look.ink,
    );
    response.on_hover_text(said);
}

fn button(ui: &mut Ui, look: &Look, at: Rect, action: &Action) -> Response {
    let id = Id::unique(("brujula-bottom", action.name));
    let response = ui.interact(at, id, Sense::click());
    response.widget_info(|| {
        if action.name == "history" {
            WidgetInfo::selected(Role::Button, true, action.on, action.said)
        } else {
            WidgetInfo::labeled(Role::Button, true, action.said)
        }
    });
    let radius = CornerRadius::same(9);
    if response.hovered() || action.on {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.09));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    icon(
        ui,
        Rect::from_center_size(at.center(), vec2(16.0, 16.0)),
        action.name,
        look.ink,
    );
    response.on_hover_text(action.said)
}

/// The spaces and the button that adds one, scrolled sideways when there are many.
fn space_bar(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    bottom: &Bottom,
    places: &mut Places,
) -> Option<Outcome> {
    let mut outcome = None;
    places.spaces.clear();
    let front = bottom.spaces.iter().find(|s| s.current).map(|s| s.id);
    let moved = places.front != front;
    places.front = front;
    places.bar = Some(at);
    let mut child = ui.new_child(UiBuilder::new().max_rect(at));
    child.set_clip_rect(at.intersect(ui.clip_rect()));
    ScrollArea::horizontal()
        .id_salt("brujula-spaces")
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            let (whole, _) =
                ui.allocate_exact_size(vec2(spaces_width(bottom), SPACE.y), Sense::hover());
            let place = |i: usize| {
                let min = pos2(whole.left() + i as f32 * (SPACE.x + GAP), whole.top());
                Rect::from_min_size(min, SPACE)
            };
            for (i, space) in bottom.spaces.iter().enumerate() {
                let rect = place(i);
                let response = ui.interact(
                    rect,
                    Id::unique(("brujula-space", space.id)),
                    Sense::click(),
                );
                response.widget_info(|| {
                    WidgetInfo::selected(Role::Button, true, space.current, space.name.as_str())
                });
                tile(ui, look, rect, &response, space.current);
                let square = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
                space_icon(ui.painter(), square, &space.icon, look.ink);
                if space.current && moved {
                    ui.scroll_to_rect_animation(rect, None, ScrollAnimation::none());
                }
                places.spaces.insert(space.id, rect);
                if response.clicked() {
                    outcome = Some(Outcome::Space(space.id));
                }
                if response.secondary_clicked() {
                    outcome = Some(Outcome::SpaceMenu(space.id, rect));
                }
                response.on_hover_text(&space.name);
            }
            let rect = place(bottom.spaces.len());
            let response = ui.interact(rect, Id::unique("brujula-new-space"), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Nuevo espacio"));
            tile(ui, look, rect, &response, false);
            icon(
                ui,
                Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
                "plus",
                look.ink,
            );
            if response.on_hover_text("Nuevo espacio").clicked() {
                outcome = Some(Outcome::NewSpace);
            }
        });
    outcome
}

fn tile(ui: &Ui, look: &Look, at: Rect, response: &Response, current: bool) {
    let radius = CornerRadius::same(9);
    if current {
        ui.painter().rect_filled(at, radius, look.accent_soft);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
}

/// The icon of a space: NDL's drawing of it, or Brújula's own for those NDL does not have.
/// False when neither can be drawn.
pub(crate) fn space_icon(painter: &Painter, at: Rect, id: &str, ink: Color32) -> bool {
    let fallback = brujula_core::icons::DEFAULT;
    let Some(own) = brujula_core::icons::get(id).or_else(|| brujula_core::icons::get(fallback))
    else {
        return false;
    };
    let style = Style::bold(ink);
    if !own.drawn_here {
        if let Some(theirs) = icons::get(own.id) {
            if icons::suite::paint_tool(painter, at, theirs, ink, accent(painter.ctx())) {
                return true;
            }
        }
    }
    let drawn = Icon {
        name: "",
        group: "",
        body: &own.body,
        bold: &[],
        accent: &[],
    };
    icons::paint(painter, at, &drawn, style)
}

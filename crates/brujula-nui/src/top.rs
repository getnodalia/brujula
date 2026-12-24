// SPDX-License-Identifier: GPL-3.0-or-later
//! What sits at the top of the sidebar: the menu, moving through pages and the address. It is the
//! title bar of the window too, so dragging its empty space moves the window.

use egui::{
    pos2, vec2, Color32, CornerRadius, Id, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo,
};

use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line, Outcome, MARGIN};

/// The row of buttons and the address field, and the gap under each.
const BAR: f32 = 48.0;
const FIELD: f32 = 40.0;
const GAP: f32 = 8.0;
/// The height of all of it.
pub const HEIGHT: f32 = BAR + FIELD + GAP;
/// A button of the bar or of the field.
const BUTTON: f32 = 24.0;

/// What the address shows before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mark {
    /// There is no page yet.
    #[default]
    Search,
    /// The lock is closed, which is true of nearly every page, so nothing is drawn.
    Safe,
    Unsafe,
}

/// A button that stays lit, or one that is only there sometimes.
pub struct Switch {
    pub on: bool,
    /// The name of a Nodalia Design icon.
    pub icon: &'static str,
    pub tip: String,
}

/// What the top shows.
#[derive(Default)]
pub struct Top {
    pub back: bool,
    pub forward: bool,
    pub loading: bool,
    /// The host of the page, or what to say where there is none.
    pub address: String,
    pub mark: Mark,
    /// The sidebar is pinned open.
    pub sidebar: bool,
    pub extensions: bool,
    /// Adding an extension or installing a web app, where the page allows it.
    pub page: Option<Switch>,
    /// The blocker, on pages with something to block.
    pub shield: Option<Switch>,
    pub star: Option<Switch>,
}

/// Draws the top at the start of `area` and says what the person did.
pub fn ui(ui: &mut Ui, look: &Look, area: Rect, top: &Top) -> Option<Outcome> {
    let bar = Rect::from_min_size(area.min, vec2(area.width(), BAR));
    let field = Rect::from_min_size(
        pos2(area.left() + MARGIN, bar.bottom()),
        vec2((area.width() - 2.0 * MARGIN).max(0.0), FIELD),
    );
    // Under the buttons, so they are pressed first. It is not reached with the Tab key.
    let title = ui.interact(bar, Id::unique("brujula-title"), Sense::CLICK | Sense::DRAG);
    let mut outcome = None;
    if title.drag_started_by(egui::PointerButton::Primary) {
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
    outcome = buttons(ui, look, bar, top).or(outcome);
    address(ui, look, field, top).or(outcome)
}

fn buttons(ui: &mut Ui, look: &Look, bar: Rect, top: &Top) -> Option<Outcome> {
    let y = bar.center().y;
    let at = |center: f32| Rect::from_center_size(pos2(center, y), vec2(BUTTON, BUTTON));
    let step = |i: f32| at(bar.left() + 20.0 + BUTTON * i);
    let mut outcome = None;

    let menu = step(0.0);
    if button(ui, look, menu, "menu", "Menú", "menu", look.ink, true).clicked() {
        outcome = Some(Outcome::Menu(menu));
    }
    // Blended and not faded, so the strokes of an icon do not add up where they cross.
    let off = look.ink.lerp_to_gamma(look.raised, 0.55);
    let back = if top.back { look.ink } else { off };
    let tip = "Atrás (Alt+←)";
    if button(
        ui,
        look,
        step(1.0),
        "back",
        tip,
        "arrow-left",
        back,
        top.back,
    )
    .clicked()
    {
        outcome = Some(Outcome::Back);
    }
    let forward = if top.forward { look.ink } else { off };
    let tip = "Adelante (Alt+→)";
    let name = "arrow-right";
    if button(
        ui,
        look,
        step(2.0),
        "forward",
        tip,
        name,
        forward,
        top.forward,
    )
    .clicked()
    {
        outcome = Some(Outcome::Forward);
    }
    let (tip, name) = if top.loading {
        ("Detener (Ctrl+R)", "stop")
    } else {
        ("Recargar (Ctrl+R)", "refresh")
    };
    if button(ui, look, step(3.0), "reload", tip, name, look.ink, true).clicked() {
        outcome = Some(Outcome::Reload);
    }
    if top.extensions {
        let ext = step(4.0);
        if button(
            ui,
            look,
            ext,
            "ext",
            "Extensiones",
            "blocks",
            look.ink,
            true,
        )
        .clicked()
        {
            outcome = Some(Outcome::Extensions(ext));
        }
    }

    let side = at(bar.right() - 20.0);
    let ink = if top.sidebar { look.accent } else { look.ink };
    let tip = "Barra lateral (Ctrl+B)";
    if switch(ui, look, side, "sidebar", tip, "sidebar", ink, top.sidebar).clicked() {
        outcome = Some(Outcome::ToggleSidebar);
    }
    outcome
}

/// The address field: pressing it opens the Spotlight; what can be done with the page is inside.
pub(crate) fn address(ui: &mut Ui, look: &Look, field: Rect, top: &Top) -> Option<Outcome> {
    let radius = CornerRadius::same(12);
    let y = field.center().y;
    let mut right = field.right() - 5.0;
    // From the right: the bookmark, the blocker, and what the page offers.
    let mut inside = Vec::new();
    for (key, switch, outcome) in [
        ("star", &top.star, Outcome::Star),
        ("shield", &top.shield, Outcome::Shield),
        ("page", &top.page, Outcome::PageAction),
    ] {
        if let Some(switch) = switch {
            let at = Rect::from_center_size(pos2(right - BUTTON / 2.0, y), vec2(BUTTON, BUTTON));
            inside.push((key, at, switch, outcome));
            right -= BUTTON;
        }
    }
    let open = Rect::from_min_max(field.min, pos2(right, field.bottom()));
    let response = ui.interact(open, Id::unique("brujula-address"), Sense::click());
    let said = match top.mark {
        Mark::Search => top.address.clone(),
        Mark::Safe => format!("Dirección: {}", top.address),
        Mark::Unsafe => format!("Dirección sin cifrar: {}", top.address),
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, said.as_str()));
    let lit = if ui.rect_contains_pointer(field) {
        0.08
    } else {
        0.06
    };
    ui.painter()
        .rect_filled(field, radius, look.ink.gamma_multiply(lit));
    if response.has_focus() {
        focus_ring(ui, look, field, radius);
    }
    let mut left = field.left() + 12.0;
    let mark = match top.mark {
        Mark::Search => Some("search"),
        Mark::Unsafe => Some("unlock"),
        Mark::Safe => None,
    };
    if let Some(name) = mark {
        icon(
            ui,
            Rect::from_center_size(pos2(left + 7.0, y), vec2(14.0, 14.0)),
            name,
            look.ink,
        );
        left += 22.0;
    }
    line(
        ui,
        pos2(left, y),
        (right - left - 4.0).max(0.0),
        &top.address,
        look.medium(13.0),
        look.ink,
    );
    let mut outcome = None;
    if response
        .on_hover_text("Buscar o escribir una dirección (Ctrl+L)")
        .clicked()
    {
        outcome = Some(Outcome::Address);
    }
    for (key, at, state, then) in inside {
        let ink = if state.on { look.accent } else { look.ink };
        let response = if key == "page" {
            button(ui, look, at, key, &state.tip, state.icon, ink, true)
        } else {
            switch(ui, look, at, key, &state.tip, state.icon, ink, state.on)
        };
        if response.clicked() {
            outcome = Some(then);
        }
    }
    outcome
}

/// A button with only an icon; `tip` is also what a screen reader calls it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn button(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    key: &str,
    tip: &str,
    name: &str,
    ink: Color32,
    enabled: bool,
) -> Response {
    quiet_button(ui, look, at, key, tip, name, ink, enabled).on_hover_text(tip)
}

/// The same without the tooltip, where the window shows it instead.
#[allow(clippy::too_many_arguments)]
pub(crate) fn quiet_button(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    key: &str,
    tip: &str,
    name: &str,
    ink: Color32,
    enabled: bool,
) -> Response {
    // They take the drag too, or a press that moves on one would drag the window.
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::DRAG
    };
    let response = ui.interact(at, Id::unique(("brujula-top", key)), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
    paint(ui, look, at, &response, name, ink, enabled);
    response
}

/// A button that says whether it is on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn switch(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    key: &str,
    tip: &str,
    name: &str,
    ink: Color32,
    on: bool,
) -> Response {
    let sense = Sense::click_and_drag();
    let response = ui.interact(at, Id::unique(("brujula-top", key)), sense);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, tip));
    paint(ui, look, at, &response, name, ink, true);
    response.on_hover_text(tip)
}

fn paint(
    ui: &Ui,
    look: &Look,
    at: Rect,
    response: &Response,
    name: &str,
    ink: Color32,
    enabled: bool,
) {
    let radius = CornerRadius::same(9);
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    let size = vec2(16.0, 16.0);
    let center: Pos2 = at.center();
    icon(ui, Rect::from_center_size(center, size), name, ink);
}

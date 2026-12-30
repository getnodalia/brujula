// SPDX-License-Identifier: GPL-3.0-or-later
//! The colour chooser of a page.

use egui::ecolor::Hsva;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Color32, CornerRadius, EventFilter, Id, Key, Modifiers, Pos2, Rect, Response, Role,
    Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::space_editor::button;

pub type Rgb = [u8; 3];

const PAD: f32 = 12.0;
const GAP: f32 = 10.0;
const SWATCH: f32 = 22.0;
const BETWEEN: f32 = 4.0;
/// Nine swatches and what is between them.
const INSIDE: f32 = 9.0 * SWATCH + 8.0 * BETWEEN;
const SQUARE: f32 = 132.0;
const STRIP: f32 = 16.0;
const FIELD: f32 = 32.0;
const BUTTON: f32 = 32.0;
/// How many colours used before are offered.
pub const RECENT: usize = 9;
/// How far an arrow key goes, of the whole way.
const STEP: f32 = 1.0 / 100.0;

/// The colours of the desktop's own chooser, by shade and then by hue.
const PALETTE: [[u32; 9]; 5] = [
    [
        0x99c1f1, 0x8ff0a4, 0xf9f06b, 0xffbe6f, 0xf66151, 0xdc8add, 0xcdab8f, 0xffffff, 0x77767b,
    ],
    [
        0x62a0ea, 0x57e389, 0xf8e45c, 0xffa348, 0xed333b, 0xc061cb, 0xb5835a, 0xf6f5f4, 0x5e5c64,
    ],
    [
        0x3584e4, 0x33d17a, 0xf6d32d, 0xff7800, 0xe01b24, 0x9141ac, 0x986a44, 0xdeddda, 0x3d3846,
    ],
    [
        0x1c71d8, 0x2ec27e, 0xf5c211, 0xe66100, 0xc01c28, 0x813d9c, 0x865e3c, 0xc0bfbc, 0x241f31,
    ],
    [
        0x1a5fb4, 0x26a269, 0xe5a50a, 0xc64600, 0xa51d2d, 0x613583, 0x63452c, 0x9a9996, 0x000000,
    ],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The colour is now this one.
    Color(Rgb),
    /// It stays.
    Done,
    /// The one from before comes back.
    Cancel,
    /// One is to be picked from the screen.
    FromScreen,
    /// A command of the text field's menu.
    Edit(Edit),
}

pub struct Picker {
    rgb: Rgb,
    /// Kept beside the colour: a grey has no hue of its own to go back to.
    hue: f32,
    saturation: f32,
    value: f32,
    /// What the field of the code says.
    code: String,
    recent: Vec<Rgb>,
    eyedropper: bool,
    opening: bool,
}

/// `#rrggbb`.
pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The colour of `#rrggbb` or `#rgb`, with or without the `#`.
pub fn parse(code: &str) -> Option<Rgb> {
    let code = code.trim();
    let code = code.strip_prefix('#').unwrap_or(code);
    if !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pair = |from: usize, len: usize| {
        let part = code.get(from..from + len)?;
        let value = u8::from_str_radix(part, 16).ok()?;
        Some(if len == 1 { value * 17 } else { value })
    };
    match code.len() {
        3 => Some([pair(0, 1)?, pair(1, 1)?, pair(2, 1)?]),
        6 => Some([pair(0, 2)?, pair(2, 2)?, pair(4, 2)?]),
        _ => None,
    }
}

/// Puts `color` first among those used before.
pub fn remember(recent: &mut Vec<Rgb>, color: Rgb) {
    recent.retain(|&kept| kept != color);
    recent.insert(0, color);
    recent.truncate(RECENT);
}

fn solid([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Hue, saturation and brightness are over the screen's own values, as everywhere else on the web.
fn of_hsv(hue: f32, saturation: f32, value: f32) -> Color32 {
    let [r, g, b] = Hsva::new(hue, saturation, value, 1.0)
        .to_rgb()
        .map(|part| (part * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

impl Picker {
    /// `recent` are colours used before; `eyedropper` says one can be picked from the screen.
    pub fn new(color: Rgb, recent: Vec<Rgb>, eyedropper: bool) -> Self {
        let mut this = Self {
            rgb: color,
            hue: 0.0,
            saturation: 0.0,
            value: 0.0,
            code: String::new(),
            recent,
            eyedropper,
            opening: true,
        };
        this.recent.truncate(RECENT);
        this.set(color);
        this
    }

    pub fn color(&self) -> Rgb {
        self.rgb
    }

    /// Takes a colour that came from elsewhere.
    pub fn set(&mut self, color: Rgb) {
        self.take(color);
        self.code = hex(color);
    }

    /// The colour and where it is in the square, leaving the code as it is typed.
    fn take(&mut self, color: Rgb) {
        let hsv = Hsva::from_rgb(color.map(|part| f32::from(part) / 255.0));
        // A grey or black keeps the hue, and black the saturation too.
        if hsv.v > 0.0 {
            if hsv.s > 0.0 {
                self.hue = hsv.h;
            }
            self.saturation = hsv.s;
        }
        self.value = hsv.v;
        self.rgb = color;
    }

    /// The colour where the square and the strip now are.
    fn follow(&mut self) {
        let color = of_hsv(self.hue, self.saturation, self.value);
        self.rgb = [color.r(), color.g(), color.b()];
        self.code = hex(self.rgb);
    }

    pub fn size(&self) -> Vec2 {
        let recent = if self.recent.is_empty() {
            0.0
        } else {
            SWATCH + GAP
        };
        let palette = 5.0 * SWATCH + 4.0 * BETWEEN;
        let height = SQUARE + STRIP + FIELD + palette + BUTTON + 4.0 * GAP + recent + 2.0 * PAD;
        vec2(INSIDE + 2.0 * PAD, height)
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        let before = self.rgb;
        let mut outcome = field::escape(ui).then_some(Outcome::Cancel);
        let area = ui.max_rect().shrink(PAD);
        let row = |top: f32, height: f32| {
            Rect::from_min_size(pos2(area.left(), top), vec2(INSIDE, height))
        };
        let square = row(area.top(), SQUARE);
        let strip = row(square.bottom() + GAP, STRIP);
        let line = row(strip.bottom() + GAP, FIELD);
        let square_id = Id::unique("brujula-color-square");
        let strip_id = Id::unique("brujula-color-strip");
        let code_id = Id::unique("brujula-color-code");
        // Enter keeps the colour; on a button or a swatch it presses it.
        let keeps = ui.memory(|m| {
            m.focused()
                .is_none_or(|id| [square_id, strip_id, code_id].contains(&id))
        });
        if keeps && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            // The field will not see the key: what it says counts from here.
            if let Some(color) = parse(&self.code) {
                self.set(color);
            }
            outcome.get_or_insert(Outcome::Done);
        }
        self.square(ui, look, square, square_id);
        self.strip(ui, look, strip, strip_id);
        if let Some(chosen) = self.line(ui, look, line, code_id) {
            outcome.get_or_insert(chosen);
        }
        let mut top = line.bottom() + GAP;
        for shades in PALETTE {
            let swatches = row(top, SWATCH);
            top += SWATCH + BETWEEN;
            for (at, shade) in shades.into_iter().enumerate() {
                let [_, r, g, b] = shade.to_be_bytes();
                self.swatch(ui, look, cell(swatches, at), [r, g, b], ("palette", shade));
            }
        }
        top += GAP - BETWEEN;
        if !self.recent.is_empty() {
            let swatches = row(top, SWATCH);
            top += SWATCH + GAP;
            for (at, color) in self.recent.clone().into_iter().enumerate() {
                self.swatch(ui, look, cell(swatches, at), color, ("recent", at));
            }
        }
        let half = (INSIDE - GAP) / 2.0;
        let cancel = Rect::from_min_size(pos2(area.left(), top), vec2(half, BUTTON));
        let done = cancel.translate(vec2(half + GAP, 0.0));
        if button(ui, look, cancel, "Cancelar", look.sunken, look.ink, true) {
            outcome = Some(Outcome::Cancel);
        }
        if button(ui, look, done, "Listo", look.accent, Color32::WHITE, true) {
            outcome = Some(Outcome::Done);
        }
        self.opening = false;
        if self.rgb != before {
            ui.ctx().request_repaint();
            // What keeps or gives up the colour says enough: the host asks which it is.
            return outcome.or(Some(Outcome::Color(self.rgb)));
        }
        outcome
    }

    /// Saturation across and brightness down, at the hue chosen.
    fn square(&mut self, ui: &mut Ui, look: &Look, at: Rect, id: Id) {
        let response = area(ui, at, id, "Saturación y brillo");
        if let Some(pos) = response.interact_pointer_pos() {
            self.saturation = ((pos.x - at.left()) / at.width()).clamp(0.0, 1.0);
            self.value = (1.0 - (pos.y - at.top()) / at.height()).clamp(0.0, 1.0);
            self.follow();
        }
        if response.has_focus() {
            let (across, down) = arrows(ui);
            if across != 0.0 || down != 0.0 {
                self.saturation = (self.saturation + across * STEP).clamp(0.0, 1.0);
                self.value = (self.value - down * STEP).clamp(0.0, 1.0);
                self.follow();
            }
        }
        // In pieces: a single one of four corners does not shade evenly.
        const PIECES: u32 = 12;
        let mut mesh = Mesh::default();
        for row in 0..=PIECES {
            for column in 0..=PIECES {
                let (x, y) = (column as f32 / PIECES as f32, row as f32 / PIECES as f32);
                let place = pos2(at.left() + x * at.width(), at.top() + y * at.height());
                mesh.colored_vertex(place, of_hsv(self.hue, x, 1.0 - y));
            }
        }
        for row in 0..PIECES {
            for column in 0..PIECES {
                let first = row * (PIECES + 1) + column;
                let under = first + PIECES + 1;
                mesh.add_triangle(first, first + 1, under);
                mesh.add_triangle(first + 1, under + 1, under);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
        let knob = pos2(
            at.left() + self.saturation * at.width(),
            at.top() + (1.0 - self.value) * at.height(),
        );
        handle(ui, knob, solid(self.rgb));
        ring(ui, look, &response, at);
    }

    /// The hues, one after another.
    fn strip(&mut self, ui: &mut Ui, look: &Look, at: Rect, id: Id) {
        let response = area(ui, at, id, "Tono");
        if let Some(pos) = response.interact_pointer_pos() {
            self.hue = ((pos.x - at.left()) / at.width()).clamp(0.0, 0.999);
            self.follow();
        }
        if response.has_focus() {
            let (across, down) = arrows(ui);
            let by = across - down;
            if by != 0.0 {
                self.hue = (self.hue + by * STEP).rem_euclid(1.0);
                self.follow();
            }
        }
        const PIECES: u32 = 24;
        let mut mesh = Mesh::default();
        for column in 0..=PIECES {
            let x = column as f32 / PIECES as f32;
            let color = of_hsv(x.min(0.999), 1.0, 1.0);
            let place = at.left() + x * at.width();
            mesh.colored_vertex(pos2(place, at.top()), color);
            mesh.colored_vertex(pos2(place, at.bottom()), color);
        }
        for column in 0..PIECES {
            let first = column * 2;
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 2, first + 1, first + 3);
        }
        ui.painter().add(Shape::mesh(mesh));
        let knob = pos2(at.left() + self.hue * at.width(), at.center().y);
        handle(ui, knob, of_hsv(self.hue, 1.0, 1.0));
        ring(ui, look, &response, at);
    }

    /// What the colour is now, its code, and the eyedropper.
    fn line(&mut self, ui: &mut Ui, look: &Look, at: Rect, id: Id) -> Option<Outcome> {
        let shown = Rect::from_min_size(at.min, vec2(FIELD, FIELD));
        ui.painter()
            .rect_filled(shown, CornerRadius::same(10), solid(self.rgb));
        ui.painter().rect_stroke(
            shown,
            CornerRadius::same(10),
            Stroke::new(1.0, look.line),
            StrokeKind::Inside,
        );
        let tail = if self.eyedropper { FIELD + GAP } else { 0.0 };
        let boxed = Rect::from_min_max(
            pos2(shown.right() + GAP, at.top()),
            pos2(at.right() - tail, at.bottom()),
        );
        let response = field::Boxed {
            id,
            name: "Código del color",
            hint: "#rrggbb",
            limit: 7,
        }
        .show(ui, look, boxed, &mut self.code);
        if self.opening {
            field::focus_all(ui, &response, id, &self.code);
        }
        if response.changed() {
            // Three digits would change the colour half way through six.
            let six = self.code.trim_start_matches('#').len() == 6;
            if let Some(color) = parse(&self.code).filter(|_| six) {
                self.take(color);
            }
        }
        let mut outcome = None;
        if response.lost_focus() {
            if let Some(color) = parse(&self.code) {
                self.take(color);
            }
            self.code = hex(self.rgb);
        }
        if let Some(edit) = field::menu(&response) {
            outcome = Some(Outcome::Edit(edit));
        }
        if self.eyedropper {
            let drop = Rect::from_min_size(pos2(at.right() - FIELD, at.top()), vec2(FIELD, FIELD));
            if picker_button(ui, look, drop) {
                outcome = Some(Outcome::FromScreen);
            }
        }
        outcome
    }

    fn swatch(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        at: Rect,
        color: Rgb,
        salt: impl std::hash::Hash + std::fmt::Debug + Copy,
    ) {
        let id = Id::unique(("brujula-color-swatch", salt));
        let response = ui.interact(at, id, Sense::click());
        let name = hex(color);
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, true, color == self.rgb, name.as_str())
        });
        let radius = CornerRadius::same(7);
        ui.painter().rect_filled(at, radius, solid(color));
        ui.painter().rect_stroke(
            at,
            radius,
            Stroke::new(1.0, look.ink.gamma_multiply(0.14)),
            StrokeKind::Inside,
        );
        if color == self.rgb {
            ui.painter().rect_stroke(
                at.expand(2.0),
                CornerRadius::same(9),
                Stroke::new(1.5, look.ink),
                StrokeKind::Outside,
            );
        }
        ring(ui, look, &response, at);
        if response.clicked() {
            self.set(color);
        }
    }
}

fn cell(row: Rect, at: usize) -> Rect {
    Rect::from_min_size(
        pos2(row.left() + at as f32 * (SWATCH + BETWEEN), row.top()),
        vec2(SWATCH, SWATCH),
    )
}

/// A part that is dragged over and answers the arrows.
fn area(ui: &mut Ui, at: Rect, id: Id, name: &str) -> Response {
    let response = ui.interact(at, id, Sense::click_and_drag());
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..EventFilter::default()
            },
        );
    });
    response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, name));
    response
}

/// How far the arrows pressed say to go, across and down.
fn arrows(ui: &Ui) -> (f32, f32) {
    ui.input_mut(|i| {
        let mut count = |key| {
            let shift = i.modifiers.shift;
            let by = if shift { 10.0 } else { 1.0 };
            i.count_and_consume_key(Modifiers::NONE, key) as f32 * by
        };
        (
            count(Key::ArrowRight) - count(Key::ArrowLeft),
            count(Key::ArrowDown) - count(Key::ArrowUp),
        )
    })
}

/// The ring under the pointer or the keys.
fn handle(ui: &Ui, at: Pos2, fill: Color32) {
    ui.painter().circle_filled(at, 7.0, fill);
    ui.painter()
        .circle_stroke(at, 7.0, Stroke::new(2.0, Color32::WHITE));
    ui.painter()
        .circle_stroke(at, 8.5, Stroke::new(1.0, Color32::from_black_alpha(90)));
}

fn ring(ui: &Ui, look: &Look, response: &Response, at: Rect) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            at.expand(2.0),
            CornerRadius::same(8),
            Stroke::new(2.0, look.accent),
            StrokeKind::Outside,
        );
    }
}

/// The button of the eyedropper.
fn picker_button(ui: &mut Ui, look: &Look, at: Rect) -> bool {
    let response = ui.interact(at, Id::unique("brujula-color-drop"), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(Role::Button, true, "Coger un color de la pantalla"));
    let radius = CornerRadius::same(10);
    ui.painter().rect_filled(at, radius, look.sunken);
    if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    let middle = at.center();
    let tip = middle + vec2(-6.0, 6.0);
    let top = middle + vec2(5.0, -5.0);
    ui.painter()
        .line_segment([tip, top], Stroke::new(2.0, look.ink));
    ui.painter().circle_filled(top, 3.5, look.ink);
    ring(ui, look, &response, at);
    response.clicked()
}

#[cfg(test)]
mod tests;

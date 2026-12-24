// SPDX-License-Identifier: GPL-3.0-or-later
//! What is inside a dialog: the notice or the question, what is written for it and its buttons.
//! The window puts it on its own dialog layer, which dims what is behind.

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Id, Key, Label, Layout, Modifiers, Rect,
    RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::space_editor::button;

/// How wide a dialog is.
pub const WIDTH: f32 = 360.0;
/// How wide one with a list is.
const WIDE: f32 = 448.0;
/// The tallest the text above the buttons gets before it scrolls.
pub const MAX_TEXT: f32 = 420.0;

const SIDE: f32 = 24.0;
const TOP: f32 = 24.0;
const UNDER_TEXT: f32 = 16.0;
const GAP: f32 = 8.0;
const FIELD: f32 = 36.0;
const BUTTON: f32 = 36.0;
const ROW: f32 = 32.0;
/// The side of the code a phone reads.
const CODE: f32 = 216.0;
/// How long the cursor blinks after the last thing the person did, as GTK does. After that it
/// stays, and nothing has to be drawn again.
const BLINK: f64 = 10.0;
/// The light margin a scanner needs around the code, in squares.
const QUIET: usize = 2;
const DANGER: Color32 = Color32::from_rgb(229, 72, 77);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Suggested,
    Destructive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub kind: Kind,
}

impl Button {
    pub fn new(label: &str, kind: Kind) -> Self {
        Self {
            label: label.to_owned(),
            kind,
        }
    }
}

struct Input {
    text: String,
    secret: bool,
    /// What was typed is being shown.
    shown: bool,
    limit: usize,
}

enum Extra {
    None,
    /// A square code of `size` squares a side, row by row, and a line under it.
    Code {
        size: usize,
        dark: Vec<bool>,
        note: String,
    },
    /// What can be done and the keys that do it.
    List(Vec<(String, String)>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The button at this place was chosen, by a click or by its key.
    Answer(usize),
    Edit(Edit),
    /// The dialog wants to be this tall.
    Height(f32),
}

pub struct Dialog {
    heading: String,
    body: String,
    buttons: Vec<Button>,
    /// What Enter does.
    default: usize,
    /// What Escape and a click outside do.
    cancel: usize,
    input: Option<Input>,
    extra: Extra,
    /// Caps lock is on, which a hidden field says.
    caps: bool,
    fresh: bool,
    answered: bool,
    /// When the person last did something.
    touched: f64,
    /// The height last asked for.
    height: f32,
}

impl Dialog {
    pub fn new(
        heading: &str,
        body: &str,
        buttons: Vec<Button>,
        default: usize,
        cancel: usize,
    ) -> Self {
        Self {
            heading: heading.to_owned(),
            body: body.to_owned(),
            buttons,
            default,
            cancel,
            input: None,
            extra: Extra::None,
            caps: false,
            fresh: true,
            answered: false,
            touched: 0.0,
            height: 0.0,
        }
    }

    /// Asks for a line of text, `initial` to start with and no longer than `limit`. A `secret`
    /// one is not shown unless the person asks.
    pub fn with_input(mut self, initial: &str, secret: bool, limit: usize) -> Self {
        self.input = Some(Input {
            text: initial.chars().take(limit).collect(),
            secret,
            shown: false,
            limit,
        });
        self
    }

    /// Shows a code of `size` squares a side, `dark` row by row, with `note` under it.
    pub fn with_code(mut self, size: usize, dark: Vec<bool>, note: &str) -> Self {
        self.extra = Extra::Code {
            size,
            dark,
            note: note.to_owned(),
        };
        self
    }

    pub fn with_list(mut self, rows: Vec<(String, String)>) -> Self {
        self.extra = Extra::List(rows);
        self
    }

    /// Changes the line under the code.
    pub fn set_note(&mut self, text: &str) {
        if let Extra::Code { note, .. } = &mut self.extra {
            text.clone_into(note);
        }
    }

    pub fn set_caps_lock(&mut self, on: bool) {
        self.caps = on;
    }

    /// The button that Escape and a click outside choose.
    pub fn cancel(&self) -> usize {
        self.cancel
    }

    /// What is written in the field.
    pub fn text(&self) -> &str {
        self.input.as_ref().map_or("", |i| &i.text)
    }

    pub fn heading(&self) -> &str {
        &self.heading
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn width(&self) -> f32 {
        match self.extra {
            Extra::List(_) => WIDE,
            _ => WIDTH,
        }
    }

    /// How tall the dialog is with these fonts, before it has been on screen.
    pub fn measure(&mut self, look: &Look) -> f32 {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::look::fonts());
        look.apply(&ctx);
        let width = self.width();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 2000.0))),
            ..Default::default()
        };
        let mut height = 0.0;
        let mut drawn = ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 2000.0));
            let mut inside = ui.new_child(UiBuilder::new().max_rect(room));
            self.text_part(&mut inside, look);
            let text = inside.min_rect().height().min(MAX_TEXT);
            height = text + self.buttons_height(ui, look);
        });
        // Nothing of this pass goes to a screen.
        drawn.textures_delta.clear();
        self.height = height;
        height
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        if self.answered {
            return None;
        }
        let (now, moved) = ui.input(|i| (i.time, !i.events.is_empty()));
        if moved || self.fresh {
            self.touched = now;
        }
        ui.visuals_mut().text_cursor.blink = now - self.touched < BLINK;
        let mut answer = field::escape(ui).then_some(self.cancel);
        // With the keyboard on nothing, Enter is for the default button.
        if ui.memory(|m| m.focused().is_none())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            answer = Some(self.default);
        }
        if self.fresh && self.input.is_none() {
            if let Some(b) = self.buttons.get(self.default) {
                let id = Id::unique(("brujula-space-button", b.label.as_str()));
                ui.memory_mut(|m| m.request_focus(id));
            }
        }

        let area = ui.max_rect();
        let buttons = self.buttons_height(ui, look);
        let room = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - buttons));
        let mut above = ui.new_child(UiBuilder::new().max_rect(room));
        above.set_clip_rect(room);
        let mut edit = None;
        let scrolled = ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut above, |ui| self.text_part(ui, look));
        if let Some((chosen, entered)) = scrolled.inner {
            edit = chosen;
            if entered {
                answer = Some(self.default);
            }
        }
        self.fresh = false;

        for (place, at) in self.button_places(ui, look, area).into_iter().enumerate() {
            let b = &self.buttons[place];
            let (fill, ink) = match b.kind {
                Kind::Plain => (look.sunken, look.ink),
                Kind::Suggested => (look.accent, Color32::WHITE),
                Kind::Destructive => (DANGER, Color32::WHITE),
            };
            if button(ui, look, at, &b.label, fill, ink, true) {
                answer = Some(place);
            }
        }

        if let Some(place) = answer {
            self.answered = true;
            return Some(Outcome::Answer(place));
        }
        if let Some(edit) = edit {
            return Some(Outcome::Edit(edit));
        }
        let wanted = scrolled.content_size.y.min(MAX_TEXT) + buttons;
        if (wanted - self.height).abs() > 0.5 {
            self.height = wanted;
            return Some(Outcome::Height(wanted));
        }
        None
    }

    /// The heading, the body and what else goes above the buttons. Says what the menu of the
    /// field asked for and whether Enter was pressed in it.
    fn text_part(&mut self, ui: &mut Ui, look: &Look) -> Option<(Option<Edit>, bool)> {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let width = ui.available_width();
        let inner = width - 2.0 * SIDE;
        ui.add_space(TOP);
        if !self.heading.is_empty() {
            let text = RichText::new(&self.heading)
                .font(look.strong(17.0))
                .color(look.ink);
            line(ui, inner, text);
        }
        if !self.body.is_empty() {
            ui.add_space(GAP);
            let text = RichText::new(&self.body)
                .font(look.regular(13.5))
                .color(look.ink);
            line(ui, inner, text);
        }
        let mut said = None;
        if self.input.is_some() {
            ui.add_space(UNDER_TEXT);
            let (row, _) = ui.allocate_exact_size(vec2(width, FIELD), Sense::hover());
            said = Some(self.input_field(ui, look, row.shrink2(vec2(SIDE, 0.0))));
            if self.caps && self.input.as_ref().is_some_and(|i| i.secret) {
                ui.add_space(GAP);
                let text = RichText::new("Bloqueo de mayúsculas activado")
                    .font(look.regular(12.5))
                    .color(look.quiet);
                line(ui, inner, text);
            }
        }
        match &self.extra {
            Extra::None => {}
            Extra::Code { size, dark, note } => {
                ui.add_space(UNDER_TEXT);
                let (row, _) = ui.allocate_exact_size(vec2(width, CODE), Sense::hover());
                let at = Rect::from_center_size(row.center(), vec2(CODE, CODE));
                code(ui, at, *size, dark);
                if !note.is_empty() {
                    ui.add_space(12.0);
                    let text = RichText::new(note)
                        .font(look.regular(12.5))
                        .color(look.quiet);
                    line(ui, inner, text);
                }
            }
            Extra::List(rows) => {
                ui.add_space(UNDER_TEXT);
                for (what, keys) in rows {
                    let (row, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
                    shortcut(ui, look, row.shrink2(vec2(SIDE, 0.0)), what, keys);
                }
            }
        }
        ui.add_space(UNDER_TEXT);
        said
    }

    fn input_field(&mut self, ui: &mut Ui, look: &Look, at: Rect) -> (Option<Edit>, bool) {
        let heading = self.heading.clone();
        let fresh = self.fresh;
        let Some(input) = &mut self.input else {
            return (None, false);
        };
        let id = Id::unique("brujula-dialog-field");
        let eye = Id::unique("brujula-dialog-eye");
        // The eye is inside the well, after the text.
        let see = input.secret.then(|| {
            Rect::from_min_max(pos2(at.right() - 68.0, at.top()), at.max).shrink2(vec2(3.0, 3.0))
        });
        let boxed = field::Boxed {
            id,
            name: &heading,
            hint: "",
            limit: input.limit,
        };
        let hidden = input.secret && !input.shown;
        let tail = see.map_or(0.0, |see| see.width());
        let response = boxed.show_as(ui, look, at, &mut input.text, hidden, tail);
        if fresh {
            field::focus_all(ui, &response, id, &input.text);
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        // Nothing hidden is cut or copied.
        let edit = field::menu_of(&response, if hidden { 2 } else { 0 });
        if let Some(see) = see {
            let pressed = ui.interact(see, eye, Sense::click());
            let shown = input.shown;
            pressed.widget_info(|| {
                WidgetInfo::selected(Role::Button, true, shown, "Mostrar la contraseña")
            });
            if pressed.hovered() {
                ui.painter()
                    .rect_filled(see, CornerRadius::same(8), look.hover);
            }
            if pressed.has_focus() {
                ui.painter().rect_stroke(
                    see,
                    CornerRadius::same(8),
                    Stroke::new(2.0, look.accent),
                    StrokeKind::Inside,
                );
            }
            ui.painter().text(
                see.center(),
                Align2::CENTER_CENTER,
                if shown { "Ocultar" } else { "Mostrar" },
                look.medium(12.0),
                look.quiet,
            );
            if pressed.clicked() {
                input.shown = !shown;
                response.request_focus();
            }
        }
        (edit, entered)
    }

    /// Whether the buttons fit side by side, each as wide as the others.
    fn side_by_side(&self, ui: &Ui, look: &Look) -> bool {
        let count = self.buttons.len() as f32;
        let each = (self.width() - 2.0 * SIDE - (count - 1.0) * GAP) / count.max(1.0);
        self.buttons.iter().all(|b| {
            let text = ui
                .painter()
                .layout_no_wrap(b.label.clone(), look.medium(13.0), look.ink);
            text.size().x + 16.0 <= each
        })
    }

    fn buttons_height(&self, ui: &Ui, look: &Look) -> f32 {
        let rows = if self.side_by_side(ui, look) {
            1
        } else {
            self.buttons.len()
        } as f32;
        rows * BUTTON + (rows - 1.0) * GAP + SIDE
    }

    /// Where each button goes, at the foot of `area`.
    fn button_places(&self, ui: &Ui, look: &Look, area: Rect) -> Vec<Rect> {
        let count = self.buttons.len();
        let inner = area.width() - 2.0 * SIDE;
        let left = area.left() + SIDE;
        let top = area.bottom() - self.buttons_height(ui, look);
        if self.side_by_side(ui, look) {
            let each = (inner - (count as f32 - 1.0) * GAP) / count as f32;
            (0..count)
                .map(|i| {
                    let x = left + i as f32 * (each + GAP);
                    Rect::from_min_size(pos2(x, top), vec2(each, BUTTON))
                })
                .collect()
        } else {
            // One under the other, what is offered first at the top.
            (0..count)
                .map(|i| {
                    let y = top + (count - 1 - i) as f32 * (BUTTON + GAP);
                    Rect::from_min_size(pos2(left, y), vec2(inner, BUTTON))
                })
                .collect()
        }
    }
}

/// Text centred on the dialog, no wider than `width`.
fn line(ui: &mut Ui, width: f32, text: RichText) {
    let at = ui.available_rect_before_wrap();
    let at = Rect::from_x_y_ranges(
        at.center().x - width / 2.0..=at.center().x + width / 2.0,
        at.y_range(),
    );
    let layout = UiBuilder::new()
        .max_rect(at)
        .layout(Layout::top_down(Align::Center));
    ui.scope_builder(layout, |ui| {
        ui.add(Label::new(text).wrap().halign(Align::Center));
    });
}

/// The code on a white card, whatever the theme: a phone reads dark squares on light.
fn code(ui: &Ui, at: Rect, size: usize, dark: &[bool]) {
    let card = CornerRadius::same(12);
    ui.painter().rect_filled(at, card, Color32::WHITE);
    ui.painter().rect_stroke(
        at,
        card,
        Stroke::new(1.0, Color32::from_black_alpha(36)),
        StrokeKind::Inside,
    );
    if size == 0 || dark.len() != size * size {
        return;
    }
    // Whole pixels for each square keeps the edges sharp, which a scanner likes.
    let ppp = ui.pixels_per_point();
    let squares = (size + 2 * QUIET) as f32;
    let cell = (at.width() * ppp / squares).floor().max(1.0) / ppp;
    let used = cell * squares;
    let snap = |v: f32| (v * ppp).round() / ppp;
    let x0 = snap(at.center().x - used / 2.0 + cell * QUIET as f32);
    let y0 = snap(at.center().y - used / 2.0 + cell * QUIET as f32);
    let ink = Color32::from_rgb(18, 18, 18);
    for (y, row) in dark.chunks(size).enumerate() {
        // Neighbours are one rectangle, so no seam shows between them.
        let mut x = 0;
        while x < row.len() {
            let start = x;
            while x < row.len() && row[x] {
                x += 1;
            }
            if x > start {
                let square = Rect::from_min_max(
                    pos2(x0 + start as f32 * cell, y0 + y as f32 * cell),
                    pos2(x0 + x as f32 * cell, y0 + (y + 1) as f32 * cell),
                );
                ui.painter().rect_filled(square, CornerRadius::ZERO, ink);
            } else {
                x += 1;
            }
        }
    }
}

/// One thing to do and, in a chip at the end of its line, the keys for it.
fn shortcut(ui: &mut Ui, look: &Look, at: Rect, what: &str, keys: &str) {
    let id = Id::unique(("brujula-dialog-row", what));
    let response = ui.interact(at, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{what}: {keys}")));
    let painter = ui.painter();
    let chip = painter.layout_no_wrap(keys.to_owned(), look.medium(12.0), look.ink);
    let well = Rect::from_min_size(
        pos2(at.right() - chip.size().x - 18.0, at.center().y - 11.0),
        vec2(chip.size().x + 18.0, 22.0),
    );
    painter.rect_filled(well, CornerRadius::same(7), look.sunken);
    painter.galley(well.center() - chip.size() / 2.0, chip, look.ink);
    let mut name =
        egui::text::LayoutJob::simple_singleline(what.to_owned(), look.regular(13.0), look.ink);
    name.wrap.max_width = (well.left() - at.left() - 12.0).max(0.0);
    name.wrap.max_rows = 1;
    name.wrap.break_anywhere = true;
    let name = painter.layout_job(name);
    painter.galley(
        pos2(at.left(), at.center().y - name.size().y / 2.0),
        name,
        look.ink,
    );
    painter.hline(at.x_range(), at.bottom(), Stroke::new(1.0, look.line));
}

#[cfg(test)]
mod tests;

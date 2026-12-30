// SPDX-License-Identifier: GPL-3.0-or-later
//! What is inside a dialog: the notice or the question, what is written for it and its buttons.
//! The window puts it on its own dialog layer, which dims what is behind.

use std::sync::Arc;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, Id, Key, Label, Layout, Modifiers, Rect,
    RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
    UiBuilder, WidgetInfo,
};

use zeroize::{Zeroize, Zeroizing};

use crate::assistant::settings::switch;
use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::picture;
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
const PICTURE: f32 = 72.0;
const SWITCH: f32 = 22.0;
const CODE_LINE: f32 = 56.0;
/// How long the cursor blinks after the last thing the person did, as GTK does. After that it
/// stays, and nothing has to be drawn again.
const BLINK: f64 = 10.0;
/// The longest password a buffer takes without moving, which would leave a copy behind.
const ROOM: usize = 256;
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
    /// Wiped when the dialog goes.
    text: Zeroizing<String>,
    /// What it is read as, and what it shows while empty.
    name: String,
    hint: String,
    secret: bool,
    /// What was typed is being shown.
    shown: bool,
    limit: usize,
}

enum Extra {
    None,
    /// A picture over the heading, the app's icon in «Acerca de». `shown` is it on the card.
    Picture {
        image: Arc<egui::ColorImage>,
        shown: Option<TextureHandle>,
    },
    /// A square code of `size` squares a side, row by row, and a line under it.
    Code {
        size: usize,
        dark: Vec<bool>,
        note: String,
    },
    /// What can be done and the keys that do it.
    List(Vec<(String, String)>),
    /// A code that changes: how much of its time is left, from one to nothing, and a line that
    /// says it in words.
    Timed {
        code: String,
        left: f32,
        note: String,
    },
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
    inputs: Vec<Input>,
    /// Why the last answer was not taken.
    error: String,
    extra: Extra,
    /// Something the person can turn on with the answer, and whether it is.
    check: Option<(String, bool)>,
    /// Caps lock is on, which a hidden field says.
    caps: bool,
    fresh: bool,
    /// The field that is to take the keyboard, with all of its text selected.
    focus: Option<usize>,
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
            inputs: Vec::new(),
            error: String::new(),
            extra: Extra::None,
            check: None,
            caps: false,
            fresh: true,
            focus: Some(0),
            answered: false,
            touched: 0.0,
            height: 0.0,
        }
    }

    /// Asks for a line of text, `initial` to start with and no longer than `limit`. A `secret`
    /// one is not shown unless the person asks.
    pub fn with_input(mut self, initial: &str, secret: bool, limit: usize) -> Self {
        let mut text = Zeroizing::new(String::with_capacity(if secret { ROOM } else { 0 }));
        text.extend(initial.chars().take(limit));
        self.inputs.push(Input {
            text,
            name: self.heading.clone(),
            hint: String::new(),
            secret,
            shown: false,
            limit,
        });
        self
    }

    /// Adds a password field that shows `hint` while empty. Enter in it goes to the next one,
    /// and in the last one does what the default button does.
    pub fn with_password(self, hint: &str) -> Self {
        self.with_field("", hint, true)
    }

    /// Adds a field read aloud as `hint`, which it shows while empty, with `initial` in it.
    pub fn with_field(mut self, initial: &str, hint: &str, secret: bool) -> Self {
        self = self.with_input(initial, secret, ROOM);
        if let Some(input) = self.inputs.last_mut() {
            hint.clone_into(&mut input.name);
            hint.clone_into(&mut input.hint);
        }
        self
    }

    /// Adds a switch named `label` under the fields.
    pub fn with_check(mut self, label: &str, on: bool) -> Self {
        self.check = Some((label.to_owned(), on));
        self
    }

    /// Whether the switch is on; false without one.
    pub fn checked(&self) -> bool {
        self.check.as_ref().is_some_and(|c| c.1)
    }

    /// Puts `image` over the heading.
    pub fn with_picture(mut self, image: egui::ColorImage) -> Self {
        self.extra = Extra::Picture {
            image: Arc::new(image),
            shown: None,
        };
        self
    }

    /// Shows `code`, with `left` of its time from one to nothing and `note` under it.
    pub fn with_timed(mut self, code: &str, left: f32, note: &str) -> Self {
        self.set_timed(code, left, note);
        self
    }

    /// Changes the code that changes with time.
    pub fn set_timed(&mut self, code: &str, left: f32, note: &str) {
        self.extra = Extra::Timed {
            code: code.to_owned(),
            left,
            note: note.to_owned(),
        };
    }

    /// The answer was taken and the dialog stays: it can be answered again.
    pub fn again(&mut self) {
        self.answered = false;
    }

    /// The answer was not taken: says `why` and, with `clear`, empties the fields and goes back
    /// to the first. Without it, the last one has the keyboard again.
    pub fn refuse(&mut self, why: &str, clear: bool) {
        why.clone_into(&mut self.error);
        self.answered = false;
        if clear {
            for input in &mut self.inputs {
                input.text.zeroize();
            }
        }
        let last = self.inputs.len().saturating_sub(1);
        self.focus = Some(if clear { 0 } else { last });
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

    /// What is written in the first field.
    pub fn text(&self) -> &str {
        self.text_of(0)
    }

    /// What is written in the field at `place`.
    pub fn text_of(&self, place: usize) -> &str {
        self.inputs.get(place).map_or("", |i| &i.text)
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
        // Nobody sees this pass, so it does not use up who takes the keyboard.
        let focus = self.focus;
        let mut drawn = ctx.run_ui(input, |ui| {
            let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 2000.0));
            let mut inside = ui.new_child(UiBuilder::new().max_rect(room));
            self.text_part(&mut inside, look);
            let text = inside.min_rect().height().min(MAX_TEXT);
            height = text + self.buttons_height(ui, look);
        });
        // Nothing of this pass goes to a screen.
        drawn.textures_delta.clear();
        self.focus = focus;
        // Sent to the measuring context only: the card gets it anew.
        if let Extra::Picture { shown, .. } = &mut self.extra {
            *shown = None;
        }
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
        if self.fresh && self.inputs.is_empty() {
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
        if let Extra::Picture { image, shown } = &mut self.extra {
            let texture = shown.get_or_insert_with(|| {
                ui.ctx()
                    .load_texture("dialog-picture", image.clone(), TextureOptions::LINEAR)
            });
            let (row, _) = ui.allocate_exact_size(vec2(width, PICTURE), Sense::hover());
            let at = Rect::from_center_size(row.center(), vec2(PICTURE, PICTURE));
            picture(ui, at, texture, 1.0);
            ui.add_space(GAP);
        }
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
        if !self.inputs.is_empty() {
            ui.add_space(UNDER_TEXT);
            let (mut edit, mut entered) = (None, false);
            for place in 0..self.inputs.len() {
                if place > 0 {
                    ui.add_space(GAP);
                }
                let (row, _) = ui.allocate_exact_size(vec2(width, FIELD), Sense::hover());
                let (chosen, enter) =
                    self.input_field(ui, look, row.shrink2(vec2(SIDE, 0.0)), place);
                edit = chosen.or(edit);
                entered |= enter;
            }
            said = Some((edit, entered));
            if self.caps && self.inputs.iter().any(|i| i.secret) {
                ui.add_space(GAP);
                let text = RichText::new("Bloqueo de mayúsculas activado")
                    .font(look.regular(12.5))
                    .color(look.quiet);
                line(ui, inner, text);
            }
        }
        if let Some((label, on)) = &mut self.check {
            ui.add_space(UNDER_TEXT);
            let (row, _) = ui.allocate_exact_size(vec2(width, SWITCH), Sense::hover());
            let row = row.shrink2(vec2(SIDE, 0.0));
            ui.painter().text(
                row.left_center(),
                Align2::LEFT_CENTER,
                label.as_str(),
                look.regular(13.5),
                look.ink,
            );
            let at = Rect::from_min_size(
                pos2(row.right() - 40.0, row.center().y - SWITCH / 2.0),
                vec2(40.0, SWITCH),
            );
            let id = Id::unique("brujula-dialog-check");
            if switch(ui, look, at, id, label, *on).clicked() {
                *on = !*on;
            }
        }
        if !self.error.is_empty() {
            ui.add_space(GAP);
            let text = RichText::new(&self.error)
                .font(look.regular(12.5))
                .color(DANGER);
            line(ui, inner, text);
        }
        match &self.extra {
            Extra::None | Extra::Picture { .. } => {}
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
            Extra::Timed { code, left, note } => {
                ui.add_space(UNDER_TEXT);
                let (row, _) = ui.allocate_exact_size(vec2(width, CODE_LINE), Sense::hover());
                timed(ui, look, row.shrink2(vec2(SIDE, 0.0)), code, *left);
                ui.add_space(12.0);
                let text = RichText::new(note)
                    .font(look.regular(12.5))
                    .color(look.quiet);
                line(ui, inner, text);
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

    /// Draws the field at `place`. Says what its menu asked for and whether Enter was pressed
    /// in it with no field after it.
    fn input_field(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        at: Rect,
        place: usize,
    ) -> (Option<Edit>, bool) {
        let focus = self.focus == Some(place);
        if focus {
            self.focus = None;
        }
        let last = place + 1 == self.inputs.len();
        let Some(input) = self.inputs.get_mut(place) else {
            return (None, false);
        };
        let id = field_id(place);
        let eye = Id::unique(("brujula-dialog-eye", place));
        // The eye is inside the well, after the text.
        let see = input.secret.then(|| {
            Rect::from_min_max(pos2(at.right() - 68.0, at.top()), at.max).shrink2(vec2(3.0, 3.0))
        });
        let boxed = field::Boxed {
            id,
            name: &input.name,
            hint: &input.hint,
            limit: input.limit,
        };
        let hidden = input.secret && !input.shown;
        let tail = see.map_or(0.0, |see| see.width());
        let response = boxed.show_as(ui, look, at, &mut input.text, hidden, tail);
        if focus {
            field::focus_all(ui, &response, id, &input.text);
        }
        let mut entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if entered && !last {
            // Taken, so the next field does not answer with the same key.
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            ui.memory_mut(|m| m.request_focus(field_id(place + 1)));
            entered = false;
        }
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

fn field_id(place: usize) -> Id {
    Id::unique(("brujula-dialog-field", place))
}

/// A code to type somewhere else, big, over what is left of its time.
fn timed(ui: &mut Ui, look: &Look, at: Rect, code: &str, left: f32) {
    let response = ui.interact(at, Id::unique("brujula-dialog-code"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, code));
    ui.painter().text(
        pos2(at.center().x, at.top() + 22.0),
        Align2::CENTER_CENTER,
        code,
        look.strong(34.0),
        look.ink,
    );
    let bar = Rect::from_min_max(pos2(at.left(), at.bottom() - 4.0), at.max);
    let round = CornerRadius::same(2);
    ui.painter().rect_filled(bar, round, look.sunken);
    let mut spent = bar;
    spent.set_width(bar.width() * left.clamp(0.0, 1.0));
    ui.painter().rect_filled(spent, round, look.accent);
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

// SPDX-License-Identifier: GPL-3.0-or-later
//! The assistant's panel: the conversation, what the assistant may see, the questions it asks
//! before it acts and the line to type in, with its settings sliding in over them. It holds no
//! logic of its own: the browser says what happened and does what the person asked.

pub mod settings;

use brujula_core::ai::markup::Span;
use egui::{
    pos2, text::LayoutJob, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily,
    FontId, Frame, Galley, Id, Key, Label, Layout, Margin, Rect, Response, Role, ScrollArea, Sense,
    Stroke, StrokeKind, TextEdit, TextFormat, Ui, UiBuilder, WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line, spinner};
use crate::space_editor::button;
use crate::top;

/// The width of the panel.
pub const WIDTH: f32 = 362.0;
const HEAD: f32 = 54.0;
const COMPOSE: f32 = 44.0;
const SIDE: f32 = 14.0;
/// How long the cursor blinks after the last thing the person did, as GTK does. After that it
/// stays put, so a panel left open draws nothing.
const BLINK: f64 = 10.0;
/// The longest thing that can be typed.
const LONGEST: usize = 4000;
const WARNING: Color32 = Color32::from_rgb(217, 119, 6);
const DANGER: Color32 = Color32::from_rgb(229, 72, 77);
const SUCCESS: Color32 = Color32::from_rgb(22, 163, 74);

/// Three things to try in an empty conversation.
const TRIES: [&str; 3] = [
    "Resume esta página",
    "¿Qué pestañas tengo abiertas?",
    "Búscame sitios baratos para viajar",
];

/// What the person answered to a question of the assistant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Yes, and the same from now on in this conversation.
    Always,
    No,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Submit(String),
    Stop,
    NewChat,
    Close,
    /// Shows the settings.
    Prefs,
    Link(String),
    Answer(Answer),
    Edit(Edit),
    Settings(settings::Outcome),
}

enum Entry {
    User(String),
    Assistant(Vec<Span>),
    /// A line of what the assistant did or was shown.
    Note(String),
    Error(String),
    Question {
        title: String,
        detail: String,
        offer_always: bool,
        answer: Option<Answer>,
    },
}

#[derive(Default)]
pub struct Assistant {
    entries: Vec<Entry>,
    input: String,
    who: String,
    sees: String,
    sees_open: bool,
    busy: bool,
    settings_open: bool,
    pub settings: settings::Pane,
    /// Something was added: the conversation goes down to it.
    to_end: bool,
    /// The keyboard goes to the line to type in.
    focus_input: bool,
    /// A question has just been asked: «Permitir» takes the keyboard.
    focus_yes: bool,
    /// When the person last did something.
    touched: f64,
}

impl Assistant {
    /// Which provider and model answer.
    pub fn set_who(&mut self, who: &str) {
        who.clone_into(&mut self.who);
    }

    /// What the assistant can see, in words.
    pub fn set_sees(&mut self, sees: &str) {
        sees.clone_into(&mut self.sees);
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn show_settings(&mut self, open: bool) {
        self.settings_open = open;
    }

    pub fn settings_open(&self) -> bool {
        self.settings_open
    }

    /// The keyboard goes to the line to type in when the panel next draws.
    pub fn focus_input(&mut self) {
        self.focus_input = true;
    }

    fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
        self.to_end = true;
    }

    pub fn add_user(&mut self, text: &str) {
        self.push(Entry::User(text.to_owned()));
    }

    pub fn add_assistant(&mut self, spans: Vec<Span>) {
        self.push(Entry::Assistant(spans));
    }

    pub fn add_note(&mut self, text: &str) {
        self.push(Entry::Note(text.to_owned()));
    }

    pub fn add_error(&mut self, text: &str) {
        self.push(Entry::Error(text.to_owned()));
    }

    /// Empties the conversation.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.focus_yes = false;
    }

    /// The assistant asks before it acts.
    pub fn ask(&mut self, title: &str, detail: &str, offer_always: bool) {
        self.cancel_question();
        self.push(Entry::Question {
            title: title.to_owned(),
            detail: detail.to_owned(),
            offer_always,
            answer: None,
        });
        self.focus_yes = true;
        // Nothing else takes the keyboard from the question.
        self.focus_input = false;
    }

    /// Shows the question that is waiting as answered «no», if there is one.
    pub fn cancel_question(&mut self) {
        for entry in &mut self.entries {
            if let Entry::Question { answer, .. } = entry {
                answer.get_or_insert(Answer::No);
            }
        }
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        let area = ui.max_rect();
        let (now, moved) = ui.input(|i| (i.time, !i.events.is_empty()));
        if moved || self.focus_input {
            self.touched = now;
        }
        ui.visuals_mut().text_cursor.blink = now - self.touched < BLINK;
        let time = if look.still { 0.0 } else { 0.22 };
        let slid = ui.ctx().animate_bool_with_time(
            Id::unique("brujula-assistant-settings"),
            self.settings_open,
            time,
        );
        let mut outcome = None;
        let at = |x: f32| {
            let mut child = UiBuilder::new().max_rect(area.translate(vec2(x * area.width(), 0.0)));
            child.layout = Some(Layout::top_down(Align::Min));
            child
        };
        if slid < 1.0 {
            let mut child = ui.new_child(at(-slid).id_salt("chat"));
            child.set_clip_rect(area);
            outcome = self.chat(&mut child, look);
        }
        if slid > 0.0 {
            let mut child = ui.new_child(at(1.0 - slid).id_salt("settings"));
            child.set_clip_rect(area);
            outcome = self
                .settings
                .ui(&mut child, look)
                .map(Outcome::Settings)
                .or(outcome);
        }
        outcome
    }

    fn chat(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        let area = ui.max_rect();
        let mut outcome = self.head(ui, look, Rect::from_min_size(area.min, vec2(WIDTH, HEAD)));
        let sees = self.sees_box(ui, look, pos2(area.left() + 12.0, area.top() + HEAD));
        let compose = Rect::from_min_max(
            pos2(area.left() + 12.0, area.bottom() - COMPOSE - 12.0),
            pos2(area.right() - 12.0, area.bottom() - 12.0),
        );
        let messages = Rect::from_min_max(
            pos2(area.left(), sees.bottom() + 4.0),
            pos2(area.right(), compose.top() - 4.0),
        );
        outcome = self.messages(ui, look, messages).or(outcome);
        self.compose(ui, look, compose).or(outcome)
    }

    fn head(&mut self, ui: &mut Ui, look: &Look, at: Rect) -> Option<Outcome> {
        let mut outcome = None;
        let badge = Rect::from_min_size(pos2(at.left() + SIDE, at.top() + 10.0), vec2(34.0, 34.0));
        ui.painter()
            .rect_filled(badge, CornerRadius::same(12), look.accent_soft);
        icon(ui, badge.shrink(8.0), "sparkle", look.accent);
        let mut right = at.right() - 8.0;
        let mut square = || {
            let rect = Rect::from_min_size(pos2(right - 28.0, at.top() + 13.0), vec2(28.0, 28.0));
            right = rect.left() - 2.0;
            rect
        };
        for (key, tip, name, then) in [
            (
                "assistant-close",
                "Cerrar el asistente",
                "close",
                Outcome::Close,
            ),
            (
                "assistant-prefs",
                "Ajustes del asistente",
                "settings",
                Outcome::Prefs,
            ),
            (
                "assistant-new",
                "Conversación nueva",
                "plus",
                Outcome::NewChat,
            ),
        ] {
            if top::button(ui, look, square(), key, tip, name, look.ink, true).clicked() {
                outcome = Some(then);
            }
        }
        let left = badge.right() + 10.0;
        let width = (right - left - 4.0).max(0.0);
        line(
            ui,
            pos2(left, at.top() + 20.0),
            width,
            "Asistente",
            look.strong(15.0),
            look.ink,
        );
        line(
            ui,
            pos2(left, at.top() + 37.0),
            width,
            &self.who,
            look.regular(11.5),
            look.faint,
        );
        outcome
    }

    /// What the assistant can see, always in view but folded to two lines: a click opens it.
    fn sees_box(&mut self, ui: &mut Ui, look: &Look, at: egui::Pos2) -> Rect {
        let width = WIDTH - 24.0;
        let mut job = LayoutJob::single_section(
            self.sees.clone(),
            TextFormat::simple(look.regular(11.5), look.quiet),
        );
        job.wrap.max_width = width - 46.0;
        if !self.sees_open {
            job.wrap.max_rows = 2;
            job.wrap.overflow_character = Some('…');
        }
        let galley = ui.painter().layout_job(job);
        let rect = Rect::from_min_size(at, vec2(width, galley.size().y + 16.0));
        let response = ui.interact(rect, Id::unique("brujula-assistant-sees"), Sense::click());
        let said = self.sees.clone();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), look.sunken);
        if response.has_focus() {
            focus_ring(ui, look, rect, CornerRadius::same(12));
        }
        let shield = Rect::from_min_size(pos2(at.x + 12.0, at.y + 9.0), vec2(14.0, 14.0));
        icon(ui, shield, "shield", look.quiet);
        ui.painter()
            .galley(pos2(at.x + 34.0, at.y + 8.0), galley, look.quiet);
        if response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Pulsa para ver todo o resumir")
            .clicked()
        {
            self.sees_open = !self.sees_open;
            ui.ctx().request_repaint();
        }
        rect
    }

    fn messages(&mut self, ui: &mut Ui, look: &Look, at: Rect) -> Option<Outcome> {
        let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt("messages"));
        child.set_clip_rect(at.intersect(ui.clip_rect()));
        let mut outcome = None;
        ScrollArea::vertical()
            .id_salt("brujula-assistant-messages")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut child, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(SIDE as i8, 6))
                    .show(ui, |ui| {
                        ui.set_width(at.width() - 2.0 * SIDE);
                        ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
                        // What is said here can be selected and copied.
                        ui.style_mut().interaction.selectable_labels = true;
                        if self.entries.is_empty() {
                            outcome = empty(ui, look);
                        }
                        let mut focus_yes = std::mem::take(&mut self.focus_yes);
                        let mut answered = false;
                        for (n, entry) in self.entries.iter_mut().enumerate() {
                            let done = ui.push_id(n, |ui| show(ui, look, entry, &mut focus_yes));
                            answered |= matches!(done.inner, Some(Outcome::Answer(_)));
                            outcome = done.inner.or(outcome.take());
                        }
                        // The buttons are gone: the keyboard goes back to the line.
                        self.focus_input |= answered;
                        if std::mem::take(&mut self.to_end) {
                            ui.scroll_to_cursor(Some(Align::BOTTOM));
                        }
                    });
            });
        outcome
    }

    fn submit(&mut self) -> Option<Outcome> {
        let text = std::mem::take(&mut self.input);
        (!text.trim().is_empty()).then_some(Outcome::Submit(text))
    }

    /// The line to type in: one rounded box with the text and the send button inside.
    fn compose(&mut self, ui: &mut Ui, look: &Look, at: Rect) -> Option<Outcome> {
        let radius = CornerRadius::same(22);
        ui.painter().rect_filled(at, radius, look.sunken);
        let send = Rect::from_center_size(pos2(at.right() - 22.0, at.center().y), vec2(32.0, 32.0));
        let mut left = at.left() + 14.0;
        if self.busy {
            let turn = Rect::from_center_size(pos2(left + 8.0, at.center().y), vec2(16.0, 16.0));
            spinner(ui, look, turn);
            left = turn.right() + 8.0;
        }
        let inner = Rect::from_min_max(pos2(left, at.top()), pos2(send.left() - 6.0, at.bottom()));
        let id = Id::unique("brujula-assistant-input");
        let edit = TextEdit::singleline(&mut self.input)
            .id(id)
            .frame(Frame::NONE)
            .font(look.regular(13.5))
            .text_color(look.ink)
            .hint_text(
                egui::RichText::new("Escribe aquí…")
                    .font(look.regular(13.5))
                    .color(look.faint),
            )
            .char_limit(LONGEST)
            .desired_width(inner.width())
            .align(Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = field::keeping_selection(ui, id, |ui| ui.put(inner, edit));
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Escribe aquí…"));
        let border = if response.has_focus() {
            look.accent
        } else {
            look.line
        };
        ui.painter()
            .rect_stroke(at, radius, Stroke::new(1.0, border), StrokeKind::Inside);
        if std::mem::take(&mut self.focus_input) {
            response.request_focus();
            ui.ctx().request_repaint();
        }
        let mut outcome = field::menu(&response).map(Outcome::Edit);
        // A field gives the keyboard up on Enter: it sends, and takes it back.
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            outcome = self.submit();
            response.request_focus();
        }
        let (name, tip) = if self.busy {
            ("stop", "Detener")
        } else {
            ("arrow-right", "Enviar")
        };
        let pressed = ui.interact(send, Id::unique("brujula-assistant-send"), Sense::click());
        pressed.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
        ui.painter().circle_filled(send.center(), 16.0, look.accent);
        if pressed.hovered() {
            ui.painter()
                .circle_filled(send.center(), 16.0, Color32::from_white_alpha(30));
        }
        if pressed.has_focus() {
            focus_ring(ui, look, send, CornerRadius::same(16));
        }
        icon(ui, send.shrink(9.0), name, Color32::WHITE);
        if pressed.on_hover_text(tip).clicked() {
            outcome = if self.busy {
                Some(Outcome::Stop)
            } else {
                self.submit()
            };
        }
        outcome
    }
}

/// The empty state: what the assistant is for, and three things to try.
fn empty(ui: &mut Ui, look: &Look) -> Option<Outcome> {
    let mut outcome = None;
    ui.add_space(30.0);
    let width = ui.available_width();
    let (halo, _) = ui.allocate_exact_size(vec2(width, 56.0), Sense::hover());
    ui.painter()
        .circle_filled(halo.center(), 28.0, look.accent_soft);
    icon(
        ui,
        Rect::from_center_size(halo.center(), vec2(26.0, 26.0)),
        "sparkle",
        look.accent,
    );
    for (text, font, ink) in [
        ("¿En qué te ayudo?", look.strong(19.0), look.ink),
        (
            "Pregunta, o pídele una tarea con tus pestañas. Antes de abrir, leer o pulsar algo, \
             te pregunta.",
            look.regular(12.5),
            look.faint,
        ),
    ] {
        let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, ink));
        job.wrap.max_width = width - 24.0;
        job.halign = Align::Center;
        let galley = ui.painter().layout_job(job);
        let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        ui.painter()
            .galley(pos2(rect.center().x, rect.top()), galley, ink);
    }
    ui.add_space(4.0);
    for text in TRIES {
        let (rect, response) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
        let radius = CornerRadius::same(14);
        if response.hovered() {
            ui.painter().rect_filled(rect, radius, look.hover);
        }
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, look.line),
            StrokeKind::Inside,
        );
        if response.has_focus() {
            focus_ring(ui, look, rect, radius);
        }
        line(
            ui,
            pos2(rect.left() + 14.0, rect.center().y),
            rect.width() - 28.0,
            text,
            look.medium(13.0),
            look.quiet,
        );
        if response.clicked() {
            outcome = Some(Outcome::Submit(text.to_owned()));
        }
    }
    outcome
}

/// One thing of the conversation.
fn show(ui: &mut Ui, look: &Look, entry: &mut Entry, focus_yes: &mut bool) -> Option<Outcome> {
    match entry {
        Entry::User(text) => {
            bubble(ui, look, text, look.accent, Color32::WHITE, Align::Max);
            None
        }
        Entry::Assistant(spans) => answer(ui, look, spans),
        Entry::Note(text) => {
            note(ui, look, text);
            None
        }
        Entry::Error(text) => {
            let fill = look.raised.lerp_to_gamma(DANGER, 0.14);
            bubble(ui, look, text, fill, DANGER, Align::Min);
            None
        }
        Entry::Question {
            title,
            detail,
            offer_always,
            answer,
        } => match answer {
            Some(answer) => {
                answered(ui, look, title, *answer);
                None
            }
            None => {
                let chosen = question(ui, look, title, detail, *offer_always, focus_yes);
                if chosen.is_some() {
                    *answer = chosen;
                    ui.ctx().request_repaint();
                }
                chosen.map(Outcome::Answer)
            }
        },
    }
}

/// Text in a coloured box, as wide as it needs, at the left or the right.
fn bubble(ui: &mut Ui, look: &Look, text: &str, fill: Color32, ink: Color32, side: Align) {
    let width = ui.available_width();
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            line_height: Some(19.0),
            ..TextFormat::simple(look.regular(13.0), ink)
        },
    );
    job.wrap.max_width = width * 0.86 - 28.0;
    let galley = ui.painter().layout_job(job);
    let size = galley.size() + vec2(28.0, 18.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let left = if side == Align::Max {
        row.right() - size.x
    } else {
        row.left()
    };
    let rect = Rect::from_min_size(pos2(left, row.top()), size);
    let radius = if side == Align::Max {
        CornerRadius {
            nw: 18,
            ne: 18,
            sw: 18,
            se: 6,
        }
    } else {
        CornerRadius::same(14)
    };
    ui.painter().rect_filled(rect, radius, fill);
    let inner = Rect::from_min_size(rect.min + vec2(14.0, 9.0), galley.size());
    ui.scope(|ui| {
        if side == Align::Max {
            // Selected text on the accent: a light veil, or the letters are lost.
            ui.visuals_mut().selection.bg_fill = Color32::from_white_alpha(96);
            ui.visuals_mut().selection.stroke.color = ink;
        }
        ui.put(inner, Label::new(galley));
    });
}

/// Where the glyphs `from..to` of `galley` are, one rectangle for each line they are on.
fn rects(galley: &Galley, from: usize, to: usize) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut at = 0;
    for placed in &galley.rows {
        let mut found: Option<Rect> = None;
        for glyph in &placed.row.glyphs {
            if (from..to).contains(&at) {
                let rect = Rect::from_min_size(
                    placed.pos + vec2(glyph.pos.x, 0.0),
                    vec2(glyph.advance_width, placed.row.height()),
                );
                found = Some(found.map_or(rect, |f| f.union(rect)));
            }
            at += 1;
        }
        at += usize::from(placed.ends_with_newline);
        out.extend(found);
    }
    out
}

/// An answer: it has no box, it reads like text on the page.
fn answer(ui: &mut Ui, look: &Look, spans: &[Span]) -> Option<Outcome> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for span in spans {
        let font = if span.code {
            FontId::new(12.0, FontFamily::Monospace)
        } else if span.bold {
            look.strong(13.0)
        } else {
            look.regular(13.0)
        };
        let mut format = TextFormat {
            line_height: Some(19.0),
            ..TextFormat::simple(font, look.ink)
        };
        if span.code {
            format.background = look.sunken;
        }
        if span.link.is_some() {
            format.color = look.accent;
            format.underline = Stroke::new(1.0, look.accent);
        }
        job.append(&span.text, 0.0, format);
    }
    let galley = ui.painter().layout_job(job);
    let drawn: Response = ui.add(Label::new(galley.clone()));
    let mut outcome = None;
    let mut from = 0;
    for (n, span) in spans.iter().enumerate() {
        let to = from + span.text.chars().count();
        if let Some(url) = &span.link {
            for (row, rect) in rects(&galley, from, to).into_iter().enumerate() {
                let rect = rect.translate(drawn.rect.min.to_vec2());
                let response =
                    ui.interact(rect, ui.unique_id().with(("link", n, row)), Sense::click());
                if row == 0 {
                    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, &span.text));
                }
                let response = response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(url.as_str());
                if response.clicked() {
                    outcome = Some(Outcome::Link(url.clone()));
                }
            }
        }
        from = to;
    }
    outcome
}

/// A line of what the assistant did or was shown: it keeps the person informed.
fn note(ui: &mut Ui, look: &Look, text: &str) {
    let name = if text.starts_with("Leyó") {
        "file-text"
    } else if text.starts_with("Abrió una búsqueda") {
        "search"
    } else if ["Abrió", "Cambió", "Cerró"]
        .iter()
        .any(|p| text.starts_with(p))
    {
        "globe"
    } else {
        "sparkle"
    };
    let width = ui.available_width();
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat::simple(look.regular(11.5), look.quiet),
    );
    job.wrap.max_width = width - 40.0;
    let galley = ui.painter().layout_job(job);
    let size = vec2(galley.size().x + 40.0, galley.size().y + 8.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let rect = Rect::from_min_size(row.min, size);
    let radius = CornerRadius::same(if galley.rows.len() > 1 { 12 } else { 255 });
    ui.painter().rect_filled(rect, radius, look.sunken);
    let mark = Rect::from_min_size(rect.min + vec2(10.0, 5.0), vec2(13.0, 13.0));
    icon(ui, mark, name, look.accent);
    ui.put(
        Rect::from_min_size(rect.min + vec2(30.0, 4.0), galley.size()),
        Label::new(galley),
    );
}

/// The question, while it waits for its answer.
fn question(
    ui: &mut Ui,
    look: &Look,
    title: &str,
    detail: &str,
    offer_always: bool,
    focus_yes: &mut bool,
) -> Option<Answer> {
    let mut chosen = None;
    let framed = Frame::NONE
        .fill(look.raised)
        .stroke(Stroke::new(1.0, look.line))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let mut job = LayoutJob::single_section(
                title.to_owned(),
                TextFormat::simple(look.strong(13.0), look.ink),
            );
            job.wrap.max_width = width - 24.0;
            let galley = ui.painter().layout_job(job);
            let (head, response) =
                ui.allocate_exact_size(vec2(width, galley.size().y.max(16.0)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
            icon(
                ui,
                Rect::from_min_size(head.min + vec2(0.0, 1.0), vec2(16.0, 16.0)),
                "shield",
                WARNING,
            );
            ui.painter()
                .galley(head.min + vec2(24.0, 0.0), galley, look.ink);
            if !detail.trim().is_empty() {
                Frame::NONE
                    .fill(look.sunken)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            Label::new(
                                egui::RichText::new(detail)
                                    .font(look.regular(12.0))
                                    .color(look.quiet),
                            )
                            .wrap(),
                        );
                    });
            }
            let (row, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
            let half = (row.width() - 8.0) / 2.0;
            let no = Rect::from_min_size(row.min, vec2(half, row.height()));
            let yes = no.translate(vec2(half + 8.0, 0.0));
            if button(ui, look, no, "Denegar", look.sunken, look.ink, true) {
                chosen = Some(Answer::No);
            }
            if button(ui, look, yes, "Permitir", look.accent, Color32::WHITE, true) {
                chosen = Some(Answer::Yes);
            }
            if std::mem::take(focus_yes) {
                let id = Id::unique(("brujula-space-button", "Permitir"));
                ui.memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
            if offer_always {
                let (all, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
                if button(
                    ui,
                    look,
                    all,
                    "Permitirlo en toda esta conversación",
                    Color32::TRANSPARENT,
                    look.quiet,
                    true,
                ) {
                    chosen = Some(Answer::Always);
                }
            }
        });
    // The mark of something that waits for the person.
    let card = framed.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(card.min + vec2(0.0, 12.0), vec2(3.0, card.height() - 24.0)),
        CornerRadius::same(2),
        WARNING,
    );
    chosen
}

/// The question once answered: its buttons are gone and the line says how.
fn answered(ui: &mut Ui, look: &Look, title: &str, answer: Answer) {
    let (said, name, ink) = match answer {
        Answer::Yes => ("Permitido", "check", SUCCESS),
        Answer::Always => ("Permitido para esta conversación", "check", SUCCESS),
        Answer::No => ("Denegado", "close", DANGER),
    };
    let text = format!("{said} · {}", title.trim_matches(|c| c == '¿' || c == '?'));
    let width = ui.available_width();
    let mut job = LayoutJob::single_section(
        text.clone(),
        TextFormat::simple(look.medium(12.0), look.quiet),
    );
    job.wrap.max_width = width - 46.0;
    let galley = ui.painter().layout_job(job);
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, galley.size().y + 14.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(14),
        Stroke::new(1.0, look.line),
        StrokeKind::Inside,
    );
    icon(
        ui,
        Rect::from_min_size(rect.min + vec2(12.0, 8.0), vec2(14.0, 14.0)),
        name,
        ink,
    );
    ui.painter()
        .galley(rect.min + vec2(34.0, 7.0), galley, look.quiet);
}

#[cfg(test)]
mod tests;

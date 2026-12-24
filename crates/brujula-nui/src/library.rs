// SPDX-License-Identifier: GPL-3.0-or-later
//! The library: the history, the downloads, the screenshots and the archived tabs, in the
//! sidebar in place of the list of tabs or, with the tabs on top, in the popover of the bar.
//! The browser makes the rows; this draws them and says which was chosen.

use std::rc::Rc;

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Modifiers, Pos2, Rect, Role,
    ScrollArea, Sense, Shadow, Stroke, StrokeKind, TextEdit, TextureHandle, Ui, UiBuilder,
    WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line, MARGIN};

/// The height of the back button and the title.
const HEAD: f32 = 34.0;
/// The height of the chooser of sections, and of the search field.
const BAR: f32 = 30.0;
/// The height of a page or a file, and of the heading of a day.
const ROW: f32 = 44.0;
const DAY: f32 = 30.0;
/// The size of the preview of a screenshot.
pub const THUMB: egui::Vec2 = vec2(56.0, 36.0);
/// How long it takes to slide in, in seconds.
const ARRIVE: f64 = 0.22;
const SEARCH: &str = "Buscar en el historial";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    History,
    Downloads,
    Captures,
    Archive,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::History,
        Section::Downloads,
        Section::Captures,
        Section::Archive,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Section::History => "Historial",
            Section::Downloads => "Descargas",
            Section::Captures => "Capturas",
            Section::Archive => "Archivo",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Section::History => "history",
            Section::Downloads => "import",
            Section::Captures => "camera",
            Section::Archive => "archive",
        }
    }
}

/// What stands for a row.
#[derive(Clone)]
pub enum Face {
    /// A page whose site has no icon.
    Globe,
    Site(TextureHandle),
    File,
    /// A screenshot, with its preview if it could be read.
    Shot(Option<TextureHandle>),
}

#[derive(Clone)]
pub struct Entry {
    pub title: String,
    /// The site, or when the file was made.
    pub detail: String,
    /// The address or the path, shown on hover.
    pub tip: String,
    pub face: Face,
}

#[derive(Clone)]
pub enum Row {
    /// «Hoy», «Ayer» or a date, over the pages of a day.
    Day(String),
    Entry(Entry),
}

#[derive(Clone, Default)]
pub struct Model {
    pub section: Section,
    pub rows: Rc<Vec<Row>>,
    /// What is said when there are no rows.
    pub empty: &'static str,
    /// Every row is drawn, even out of sight, for a screen reader.
    pub every_row: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Back to the tabs.
    Back,
    Show(Section),
    /// What is typed in the search changed.
    Search(String),
    /// The row at this place was chosen.
    Open(usize),
    /// From the menu of the search.
    Edit(Edit),
    /// Escape with nothing to clear: the keyboard goes back to the page.
    Leave,
}

#[derive(Default)]
pub struct Library {
    query: String,
    /// The search takes the keyboard.
    fresh: bool,
    /// The list starts from the top: it has just been opened, or lists something else.
    top: bool,
    /// Whether it slides in, and since when.
    slides: bool,
    since: Option<f64>,
}

impl Library {
    /// The library is opening, with `query` in its search. With `slide` it comes in from the side.
    pub fn open(&mut self, query: &str, slide: bool) {
        query.clone_into(&mut self.query);
        self.fresh = true;
        self.top = true;
        self.slides = slide;
        self.since = None;
    }

    /// Draws the library over `area` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look, area: Rect, model: &Model) -> Option<Outcome> {
        let mut outcome = self.escape(ui);
        let shift = self.shift(ui, look, area.width());
        let at = area.translate(vec2(shift, 0.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(at));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        outcome = head(&mut ui, look, at).or(outcome);
        let mut top = at.top() + HEAD;
        let chooser = Rect::from_min_size(
            pos2(at.left() + MARGIN, top),
            vec2((at.width() - 2.0 * MARGIN).max(0.0), BAR),
        );
        outcome = sections(&mut ui, look, chooser, model.section).or(outcome);
        top += BAR + 6.0;
        if model.section == Section::History {
            let field = Rect::from_min_size(pos2(chooser.left(), top), chooser.size());
            outcome = self.search(&mut ui, look, field).or(outcome);
            top += BAR + 6.0;
        } else {
            self.fresh = false;
        }
        let list = Rect::from_min_max(pos2(at.left(), top), pos2(at.right(), at.bottom().max(top)));
        let from_top = std::mem::take(&mut self.top);
        outcome = rows(&mut ui, look, list, area, model, from_top).or(outcome);
        if matches!(outcome, Some(Outcome::Show(_) | Outcome::Search(_))) {
            self.top = true;
        }
        outcome
    }

    /// Escape empties the search first, then gives the keyboard back.
    fn escape(&mut self, ui: &Ui) -> Option<Outcome> {
        if !ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            return None;
        }
        if self.query.is_empty() {
            if let Some(id) = ui.ctx().memory(|m| m.focused()) {
                ui.ctx().memory_mut(|m| m.surrender_focus(id));
            }
            Some(Outcome::Leave)
        } else {
            self.query.clear();
            // Escape takes the keyboard off a field; it stays in this one.
            self.fresh = true;
            Some(Outcome::Search(String::new()))
        }
    }

    /// How far to the right it still is while it slides in.
    fn shift(&mut self, ui: &Ui, look: &Look, width: f32) -> f32 {
        if !self.slides || look.still {
            return 0.0;
        }
        let now = ui.input(|i| i.time);
        let t = ((now - *self.since.get_or_insert(now)) / ARRIVE).clamp(0.0, 1.0) as f32;
        if t < 1.0 {
            ui.ctx().request_repaint();
        } else {
            self.slides = false;
        }
        width * (1.0 - t).powi(3)
    }

    fn search(&mut self, ui: &mut Ui, look: &Look, field: Rect) -> Option<Outcome> {
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(field, radius, look.sunken);
        icon(
            ui,
            Rect::from_center_size(
                pos2(field.left() + 16.0, field.center().y),
                vec2(14.0, 14.0),
            ),
            "search",
            look.faint,
        );
        let mut outcome = None;
        let mut right = field.right() - 6.0;
        if !self.query.is_empty() {
            let at = Rect::from_center_size(
                pos2(field.right() - 15.0, field.center().y),
                vec2(22.0, 22.0),
            );
            right = at.left() - 2.0;
            let clear = ui.interact(at, Id::unique("brujula-library-clear"), Sense::click());
            clear.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Borrar la búsqueda"));
            if clear.hovered() {
                ui.painter()
                    .rect_filled(at, CornerRadius::same(11), look.hover);
            }
            if clear.has_focus() {
                focus_ring(ui, look, at, CornerRadius::same(11));
            }
            icon(ui, at.shrink(5.0), "close", look.quiet);
            if clear.on_hover_text("Borrar la búsqueda").clicked() {
                self.query.clear();
                self.fresh = true;
                outcome = Some(Outcome::Search(String::new()));
            }
        }
        let inner = Rect::from_min_max(
            pos2(field.left() + 30.0, field.top()),
            pos2(right.max(field.left() + 31.0), field.bottom()),
        );
        let id = Id::unique("brujula-library-search");
        let edit = TextEdit::singleline(&mut self.query)
            .id(id)
            .frame(Frame::NONE)
            .font(look.regular(13.0))
            .text_color(look.ink)
            .hint_text(
                egui::RichText::new(SEARCH)
                    .font(look.regular(13.0))
                    .color(look.faint),
            )
            .desired_width(inner.width())
            .align(Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = field::keeping_selection(ui, id, |ui| ui.put(inner, edit));
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, SEARCH));
        if let Some(edit) = field::menu(&response) {
            outcome = Some(Outcome::Edit(edit));
        }
        if response.changed() {
            outcome = Some(Outcome::Search(self.query.clone()));
        }
        if self.fresh {
            self.fresh = false;
            response.request_focus();
            ui.ctx().request_repaint();
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                field,
                radius,
                Stroke::new(1.5, look.accent),
                StrokeKind::Inside,
            );
        }
        outcome
    }
}

/// The way back to the tabs, and what this is.
fn head(ui: &mut Ui, look: &Look, at: Rect) -> Option<Outcome> {
    let back = Rect::from_min_size(pos2(at.left() + MARGIN, at.top() + 2.0), vec2(28.0, 28.0));
    let response = ui.interact(back, Id::unique("brujula-library-back"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Volver a las pestañas"));
    if response.hovered() {
        ui.painter()
            .rect_filled(back, CornerRadius::same(9), look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, back, CornerRadius::same(9));
    }
    icon(ui, back.shrink(6.0), "arrow-left", look.ink);
    let title = Rect::from_min_max(
        pos2(back.right() + 8.0, back.top()),
        pos2((at.right() - 8.0).max(back.right() + 8.0), back.bottom()),
    );
    line(
        ui,
        title.left_center(),
        title.width(),
        "Biblioteca",
        look.strong(15.0),
        look.ink,
    );
    said(ui, title, "brujula-library-title", "Biblioteca");
    response
        .on_hover_text("Volver a las pestañas")
        .clicked()
        .then_some(Outcome::Back)
}

/// Tells a screen reader of words that are only painted.
fn said(ui: &Ui, at: Rect, id: impl egui::AsIdSalt, words: &str) {
    ui.interact(at, Id::unique(id), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
}

/// One button per section, in one track. Four names side by side never fit the sidebar.
fn sections(ui: &mut Ui, look: &Look, track: Rect, current: Section) -> Option<Outcome> {
    ui.painter()
        .rect_filled(track, CornerRadius::same(10), look.sunken);
    let inner = track.shrink(2.0);
    let width = inner.width() / Section::ALL.len() as f32;
    let mut outcome = None;
    for (i, section) in Section::ALL.into_iter().enumerate() {
        let at = Rect::from_min_size(
            pos2(inner.left() + i as f32 * width, inner.top()),
            vec2(width, inner.height()),
        );
        let response = ui.interact(
            at,
            Id::unique(("brujula-library-section", i)),
            Sense::click(),
        );
        let chosen = section == current;
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, section.name()));
        let radius = CornerRadius::same(8);
        if chosen {
            ui.painter().add(
                Shadow {
                    offset: [0, 1],
                    blur: 3,
                    spread: 0,
                    color: Color32::from_black_alpha(if look.dark { 60 } else { 24 }),
                }
                .as_shape(at, radius),
            );
            ui.painter().rect_filled(at, radius, look.raised);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(at, radius, look.ink.gamma_multiply(0.06));
        }
        if response.has_focus() {
            focus_ring(ui, look, at, radius);
        }
        icon(
            ui,
            Rect::from_center_size(at.center(), vec2(15.0, 15.0)),
            section.icon(),
            if chosen { look.ink } else { look.quiet },
        );
        if response.on_hover_text(section.name()).clicked() && !chosen {
            outcome = Some(Outcome::Show(section));
        }
    }
    outcome
}

/// The list, or what is said when there is nothing in it. `window` is what of it can be seen.
fn rows(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    window: Rect,
    model: &Model,
    from_top: bool,
) -> Option<Outcome> {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.set_clip_rect(rect.intersect(window));
    if model.rows.is_empty() {
        let mut job = egui::text::LayoutJob::single_section(
            model.empty.to_owned(),
            egui::TextFormat::simple(look.regular(12.5), look.faint),
        );
        job.wrap.max_width = (rect.width() - 2.0 * (MARGIN + 8.0)).max(1.0);
        job.halign = egui::Align::Center;
        let galley = child.painter().layout_job(job);
        let at = pos2(rect.center().x, rect.top() + 18.0);
        child.painter().galley(at, galley, look.faint);
        let at = Rect::from_min_size(
            pos2(rect.left(), rect.top() + 12.0),
            vec2(rect.width(), ROW),
        );
        said(&child, at, "brujula-library-empty", model.empty);
        return None;
    }
    let mut outcome = None;
    let mut scroll = ScrollArea::vertical()
        .id_salt("brujula-library")
        .auto_shrink([false, false]);
    if from_top {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    scroll.show(&mut child, |ui| {
        for (index, row) in model.rows.iter().enumerate() {
            let height = match row {
                Row::Day(_) => DAY,
                Row::Entry(_) => ROW,
            };
            let (slot, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let seen = model.every_row || ui.is_rect_visible(slot);
            let slot = slot.shrink2(vec2(MARGIN, 0.0));
            match row {
                Row::Day(day) => {
                    said(ui, slot, ("brujula-library-day", index), day);
                    if seen {
                        line(
                            ui,
                            pos2(slot.left() + 12.0, slot.bottom() - 10.0),
                            (slot.width() - 20.0).max(0.0),
                            day,
                            look.strong(11.0),
                            look.faint,
                        );
                    }
                }
                Row::Entry(e) => {
                    if entry(ui, look, slot.shrink2(vec2(0.0, 1.0)), index, e, seen) {
                        outcome = Some(Outcome::Open(index));
                    }
                }
            }
        }
    });
    outcome
}

/// A page or a file. `seen`: whether it is worth painting. Says whether it was chosen.
fn entry(ui: &mut Ui, look: &Look, rect: Rect, index: usize, entry: &Entry, seen: bool) -> bool {
    let response = ui.interact(
        rect,
        Id::unique(("brujula-library-row", index)),
        Sense::click(),
    );
    response.widget_info(|| {
        WidgetInfo::selected(
            Role::ListBoxOption,
            true,
            false,
            format!("{}, {}", entry.title, entry.detail),
        )
    });
    // The keyboard brings the row it moves to into sight.
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if seen {
        let radius = CornerRadius::same(11);
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, radius, look.ink.gamma_multiply(0.06));
        }
        if response.has_focus() {
            focus_ring(ui, look, rect, radius);
        }
        let y = rect.center().y;
        let mut left = rect.left() + 10.0;
        let small = Rect::from_center_size(pos2(left + 8.0, y), vec2(16.0, 16.0));
        match &entry.face {
            Face::Globe => {
                icon(ui, small.shrink(1.0), "globe", look.quiet);
                left += 26.0;
            }
            Face::Site(texture) => {
                fitted(ui, small, texture);
                left += 26.0;
            }
            Face::File => {
                icon(ui, small, "file", look.quiet);
                left += 26.0;
            }
            Face::Shot(texture) => {
                let at = Rect::from_min_size(pos2(left - 2.0, y - THUMB.y / 2.0), THUMB);
                thumb(ui, look, at, texture.as_ref());
                left = at.right() + 10.0;
            }
        }
        let width = (rect.right() - 8.0 - left).max(0.0);
        let font = look.medium(12.5);
        // A file keeps both ends of its name: the number at the end tells one from another.
        let title = if matches!(entry.face, Face::File | Face::Shot(_)) {
            middle(ui, &entry.title, &font, width)
        } else {
            entry.title.clone()
        };
        line(ui, pos2(left, y - 8.0), width, &title, font, look.ink);
        line(
            ui,
            pos2(left, y + 9.0),
            width,
            &entry.detail,
            look.regular(11.0),
            look.faint,
        );
    }
    response.on_hover_text(entry.tip.as_str()).clicked()
}

/// `text` with its middle left out, if it is wider than `width`.
pub(crate) fn middle(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
    let wide = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), font.clone(), Color32::BLACK)
            .size()
            .x
            > width
    };
    if !wide(text) {
        return text.to_owned();
    }
    let letters: Vec<char> = text.chars().collect();
    let cut = |keep: usize| {
        let start: String = letters[..keep.div_ceil(2)].iter().collect();
        let end: String = letters[letters.len() - keep / 2..].iter().collect();
        format!("{start}…{end}")
    };
    // The most letters that fit, by halves.
    let (mut fits, mut over) = (0, letters.len());
    while over - fits > 1 {
        let half = (fits + over) / 2;
        if wide(&cut(half)) {
            over = half;
        } else {
            fits = half;
        }
    }
    cut(fits)
}

/// The icon of a site, whole and centred.
fn fitted(ui: &Ui, at: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let scale = (at.width() / size.x).min(at.height() / size.y);
    ui.painter().image(
        texture.id(),
        Rect::from_center_size(at.center(), size * scale),
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// The preview of a screenshot, filling its frame with its corners rounded.
fn thumb(ui: &Ui, look: &Look, at: Rect, texture: Option<&TextureHandle>) {
    let radius = CornerRadius::same(6);
    let Some(texture) = texture else {
        ui.painter().rect_filled(at, radius, look.sunken);
        icon(
            ui,
            Rect::from_center_size(at.center(), vec2(16.0, 16.0)),
            "camera",
            look.faint,
        );
        return;
    };
    // What is cut off is the same at both sides.
    let size = texture.size_vec2();
    let scale = (at.width() / size.x).max(at.height() / size.y);
    let part = vec2(
        at.width() / (size.x * scale),
        at.height() / (size.y * scale),
    );
    let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
    ui.painter().add(
        egui::epaint::RectShape::filled(at, radius, Color32::WHITE).with_texture(texture.id(), uv),
    );
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
//! The Spotlight: a centred search box over the page. This is only the view: the browser says
//! what to list for a text and carries out what the person chose.

use egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use egui::text::{CCursor, CCursorRange};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Margin, Modifiers, Pos2,
    Rect, Role, ScrollArea, Sense, Shadow, Stroke, StrokeKind, TextEdit, TextureHandle, Ui,
    UiBuilder, WidgetInfo,
};
use nodalia_theme::icons;

use crate::look::Look;

const WIDTH: f32 = 560.0;
/// The tallest the card gets: the field, three lines of bookmarks and the results.
const TALL: f32 = 600.0;
/// Room around the card for its shadow.
const SHADE_SIDE: f32 = 40.0;
const SHADE_TOP: f32 = 24.0;
const SHADE_BELOW: f32 = 56.0;
const FIELD: f32 = 44.0;
const ROW: f32 = 46.0;
const RESULTS: f32 = 368.0;
const TILE: f32 = 40.0;
const TILE_GAP: f32 = 6.0;
const TILES_PER_LINE: usize = 10;
/// How long the card takes to arrive, in seconds.
const ARRIVE: f64 = 0.2;
/// How long the cursor blinks after the last thing the person did, as GTK does. After that it
/// stays put, so a Spotlight left open draws nothing.
const BLINK: f64 = 10.0;

/// The id of the text field, so the host can tell where the keyboard is.
pub const FIELD_ID: &str = "brujula-spotlight-field";

/// A row of the list.
pub struct Row {
    pub title: String,
    pub detail: String,
    /// The name of a Nodalia Design icon.
    pub icon: String,
    /// The site's own icon, when there is one; it replaces `icon`.
    pub favicon: Option<TextureHandle>,
}

/// A bookmark shown as an icon alone while nothing is typed.
pub struct Tile {
    pub title: String,
    pub initial: String,
    pub favicon: Option<TextureHandle>,
}

/// What to show for a text.
#[derive(Default)]
pub struct Results {
    pub rows: Vec<Row>,
    pub tiles: Vec<Tile>,
}

/// What the person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Carry out the row at this place.
    Run(usize),
    /// Open the tile at this place.
    RunTile(usize),
    Close,
}

/// Where the view goes in a window of `width` by `height` points: the card with room for its
/// shadow, and no more, so the graphics memory it takes does not grow with the window. The dim
/// behind it, and a click out there, are the host's.
pub fn placement(width: f32, height: f32) -> Rect {
    // The card sits a little above the middle, leaving room under the field for the results.
    let room = height - 60.0 - RESULTS - 32.0;
    let card = (height * 0.4 - 30.0).min(room).max(SHADE_TOP);
    let wide = (WIDTH + 2.0 * SHADE_SIDE).min(width).max(0.0);
    let top = card - SHADE_TOP;
    let tall = (SHADE_TOP + TALL + SHADE_BELOW).min(height - top).max(0.0);
    Rect::from_min_size(pos2((width - wide) / 2.0, top), vec2(wide, tall))
}

#[derive(Default)]
pub struct Spotlight {
    text: String,
    results: Results,
    selected: usize,
    /// Just opened: take the keyboard and select the whole text.
    fresh: bool,
    /// The results are not the ones of `text` yet.
    stale: bool,
    /// The keyboard moved the selection: keep it in view.
    follow: bool,
    /// When it arrived, for the animation.
    since: Option<f64>,
    /// When the person last did something.
    touched: f64,
}

impl Spotlight {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts over with `initial` in the field, selected, so typing replaces it.
    pub fn open(&mut self, initial: &str) {
        self.text = initial.to_owned();
        self.results = Results::default();
        self.selected = 0;
        self.fresh = true;
        self.stale = true;
        self.since = None;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Draws in `ui`, which is the rectangle `placement` gives, and says what the person did. `query` is asked whenever the
    /// text changes, before Enter is looked at, so Enter never runs a row of an older text.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        query: &mut dyn FnMut(&egui::Context, &str) -> Results,
    ) -> Option<Outcome> {
        let screen = ui.max_rect();
        let now = ui.input(|i| i.time);
        if self.since.is_none() || ui.input(|i| !i.events.is_empty()) {
            self.touched = now;
        }
        ui.visuals_mut().text_cursor.blink = now - self.touched < BLINK;
        let since = *self.since.get_or_insert(now);
        let t = if look.still {
            1.0
        } else {
            ((now - since) / ARRIVE).clamp(0.0, 1.0) as f32
        };
        let eased = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ui.ctx().request_repaint();
        }

        // Before the field, which would take these for itself.
        let (down, up, enter, escape) = ui.input_mut(|i| {
            let back = i.consume_key(Modifiers::SHIFT, Key::Tab);
            let next = i.consume_key(Modifiers::NONE, Key::Tab);
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown) || next,
                i.consume_key(Modifiers::NONE, Key::ArrowUp) || back,
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });

        let width = WIDTH.min(screen.width() - 24.0);
        let left = screen.center().x - width / 2.0;
        let area = Rect::from_min_max(
            pos2(left, screen.top() + SHADE_TOP + (1.0 - eased) * 8.0),
            pos2(left + width, screen.bottom()),
        );

        let mut outcome = None;
        let card = ui
            .scope_builder(UiBuilder::new().max_rect(area), |ui| {
                ui.set_opacity(eased);
                Frame::new()
                    .fill(look.raised)
                    .stroke(Stroke::new(1.0, look.line))
                    .corner_radius(CornerRadius::same(20))
                    .shadow(Shadow {
                        offset: [0, 16],
                        blur: 48,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    })
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(width - 26.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                        self.field(ui, look);
                        if self.stale {
                            self.stale = false;
                            self.results = query(ui.ctx(), &self.text);
                            self.selected = 0;
                        }
                        let count = self.results.rows.len();
                        if count > 0 && (down || up) {
                            let step = if down { 1 } else { count - 1 };
                            self.selected = (self.selected + step) % count;
                            self.follow = true;
                        }
                        if enter && count > 0 {
                            outcome = Some(Outcome::Run(self.selected));
                        }
                        if let Some(tile) = self.tiles(ui, look) {
                            outcome = Some(Outcome::RunTile(tile));
                        }
                        if let Some(row) = self.rows(ui, look) {
                            outcome = Some(Outcome::Run(row));
                        }
                    });
            })
            .response
            .rect;

        // A click, not a press: a selection dragged out of the card does not close it.
        let outside = ui.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p: Pos2| !card.contains(p))
        });
        if escape || outside {
            outcome = Some(Outcome::Close);
        }
        outcome
    }

    fn field(&mut self, ui: &mut Ui, look: &Look) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), FIELD), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), look.sunken);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.5, look.accent),
            StrokeKind::Inside,
        );
        let mut left = rect.left() + 14.0;
        if let Some(icon) = icons::get("search") {
            let at = Rect::from_center_size(pos2(left + 8.0, rect.center().y), vec2(16.0, 16.0));
            icons::suite::paint_tool(ui.painter(), at, icon, look.quiet, look.accent);
            left += 26.0;
        }
        let inner = Rect::from_min_max(
            pos2(left, rect.top()),
            pos2(rect.right() - 12.0, rect.bottom()),
        );
        let id = Id::unique(FIELD_ID);
        let edit = TextEdit::singleline(&mut self.text)
            .id(id)
            .frame(Frame::NONE)
            .font(look.regular(15.0))
            .text_color(look.ink)
            .hint_text(
                egui::RichText::new("Buscar o escribir una dirección")
                    .font(look.regular(15.0))
                    .color(look.faint),
            )
            .desired_width(inner.width())
            .align(egui::Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = ui.put(inner, edit);
        response.widget_info(|| {
            WidgetInfo::labeled(Role::TextInput, true, "Buscar o escribir una dirección")
        });
        if response.changed() {
            self.stale = true;
        }
        if self.fresh {
            self.fresh = false;
            response.request_focus();
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(self.text.chars().count()),
            )));
            state.store(ui.ctx(), id);
            ui.ctx().request_repaint();
        } else if !response.has_focus() {
            // The field keeps the keyboard for as long as the Spotlight is up.
            response.request_focus();
        }
    }

    fn tiles(&self, ui: &mut Ui, look: &Look) -> Option<usize> {
        let tiles = &self.results.tiles;
        if tiles.is_empty() {
            return None;
        }
        let width = ui.available_width();
        let fit = ((width + TILE_GAP) / (TILE + TILE_GAP)).floor() as usize;
        let per_line = fit.clamp(1, TILES_PER_LINE);
        let mut chosen = None;
        for (line, chunk) in tiles.chunks(per_line).enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(width, TILE), Sense::hover());
            let used = chunk.len() as f32 * (TILE + TILE_GAP) - TILE_GAP;
            let mut x = rect.center().x - used / 2.0;
            for (i, tile) in chunk.iter().enumerate() {
                let index = line * per_line + i;
                let at = Rect::from_min_size(pos2(x, rect.top()), vec2(TILE, TILE));
                x += TILE + TILE_GAP;
                let response = ui.interact(at, Id::unique(("brujula-tile", index)), Sense::click());
                response
                    .widget_info(|| WidgetInfo::labeled(Role::Button, true, tile.title.as_str()));
                let fill = if response.hovered() { 0.16 } else { 0.08 };
                ui.painter()
                    .rect_filled(at, CornerRadius::same(12), look.ink.gamma_multiply(fill));
                match &tile.favicon {
                    Some(texture) => picture(ui, at.shrink(8.0), texture),
                    None => {
                        ui.painter().text(
                            at.center(),
                            Align2::CENTER_CENTER,
                            &tile.initial,
                            look.strong(16.0),
                            look.accent,
                        );
                    }
                }
                if response.on_hover_text(&tile.title).clicked() {
                    chosen = Some(index);
                }
            }
        }
        chosen
    }

    fn rows(&mut self, ui: &mut Ui, look: &Look) -> Option<usize> {
        if self.results.rows.is_empty() {
            return None;
        }
        let follow = std::mem::take(&mut self.follow);
        let selected = self.selected;
        let rows = &self.results.rows;
        let mut chosen = None;
        ScrollArea::vertical()
            .max_height(RESULTS)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (index, row) in rows.iter().enumerate() {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    let current = index == selected;
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::ListBoxOption, true, current, row.title.as_str())
                    });
                    if current {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(12), look.accent_soft);
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(12),
                            look.ink.gamma_multiply(0.05),
                        );
                    }
                    draw_row(ui, look, rect, row, current);
                    if follow && current {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        chosen = Some(index);
                    }
                }
            });
        chosen
    }
}

/// The Nodalia Design name of an icon the browser calls by its name in GTK's icon theme.
pub fn icon_name(gtk_name: &str) -> &str {
    let name = gtk_name.strip_prefix("ndl-").unwrap_or(gtk_name);
    name.strip_suffix("-symbolic").unwrap_or(name)
}

fn draw_row(ui: &mut Ui, look: &Look, rect: Rect, row: &Row, current: bool) {
    let at = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0));
    match &row.favicon {
        Some(texture) => picture(ui, at, texture),
        None => {
            if let Some(icon) = icons::get(&row.icon).or_else(|| icons::get("globe")) {
                icons::suite::paint_tool(ui.painter(), at, icon, look.quiet, look.accent);
            }
        }
    }
    let left = rect.left() + 40.0;
    let width = rect.right() - 12.0 - left;
    let title = if current {
        look.medium(14.0)
    } else {
        look.regular(14.0)
    };
    if row.detail.is_empty() {
        line(
            ui,
            pos2(left, rect.center().y),
            width,
            &row.title,
            title,
            look.ink,
        );
    } else {
        line(
            ui,
            pos2(left, rect.center().y - 8.0),
            width,
            &row.title,
            title,
            look.ink,
        );
        line(
            ui,
            pos2(left, rect.center().y + 10.0),
            width,
            &row.detail,
            look.regular(12.0),
            look.quiet,
        );
    }
}

/// One line of text centred on `left.y`, cut with an ellipsis at `width`.
fn line(ui: &Ui, left: Pos2, width: f32, text: &str, font: FontId, ink: Color32) {
    let mut job = LayoutJob::single_section(text.replace('\n', " "), TextFormat::simple(font, ink));
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let at = pos2(left.x, left.y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

fn picture(ui: &Ui, at: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let scale = (at.width() / size.x).min(at.height() / size.y);
    let fitted = Rect::from_center_size(at.center(), size * scale);
    ui.painter().image(
        texture.id(),
        fitted,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    use super::*;

    struct Seen {
        asked: Vec<String>,
        outcome: Option<Outcome>,
    }

    /// A row per letter typed, titled after its place.
    fn answer(text: &str) -> Results {
        Results {
            rows: (0..text.chars().count().min(5))
                .map(|i| Row {
                    title: format!("fila {i} de {text}"),
                    detail: String::new(),
                    icon: "globe".to_owned(),
                    favicon: None,
                })
                .collect(),
            tiles: if text.is_empty() {
                vec![Tile {
                    title: "Marcador".to_owned(),
                    initial: "M".to_owned(),
                    favicon: None,
                }]
            } else {
                Vec::new()
            },
        }
    }

    fn harness(initial: &str) -> (Harness<'static>, Rc<RefCell<Seen>>) {
        let seen = Rc::new(RefCell::new(Seen {
            asked: Vec::new(),
            outcome: None,
        }));
        let theirs = seen.clone();
        let look = Look::new(false, "#0c9a58", true);
        let mut view = Spotlight::new();
        view.open(initial);
        let mut ready = false;
        let harness = Harness::builder()
            .with_size(vec2(1100.0, 700.0))
            .build_ui(move |ui| {
                if !ready {
                    ui.ctx().set_fonts(crate::look::fonts());
                    look.apply(ui.ctx());
                    ready = true;
                    ui.ctx().request_repaint();
                    return;
                }
                let seen = theirs.clone();
                let outcome = view.ui(ui, &look, &mut |_, text| {
                    seen.borrow_mut().asked.push(text.to_owned());
                    answer(text)
                });
                if outcome.is_some() {
                    theirs.borrow_mut().outcome = outcome;
                }
            });
        (harness, seen)
    }

    #[test]
    fn the_area_holds_the_card_and_does_not_grow_with_the_window() {
        let small = placement(1280.0, 800.0);
        let large = placement(3840.0, 2160.0);
        assert_eq!(small.width(), large.width());
        assert_eq!(small.height().max(large.height()), large.height());
        assert!(large.height() <= SHADE_TOP + TALL + SHADE_BELOW);
        // The card starts where it did when the view covered the window.
        assert_eq!(small.top() + SHADE_TOP, 800.0 * 0.4 - 30.0);
        for (w, h) in [(320.0, 240.0), (0.0, 0.0), (700.0, 3000.0)] {
            let at = placement(w, h);
            assert!(at.left() >= 0.0 && at.right() <= w && at.top() >= 0.0);
            assert!(at.width() >= 0.0 && at.height() >= 0.0);
        }
    }

    #[test]
    fn what_is_typed_replaces_the_address_and_enter_runs_the_first_row() {
        let (mut h, seen) = harness("https://example.org/");
        h.run_steps(3);
        h.event(egui::Event::Text("abc".to_owned()));
        h.key_press(Key::Enter);
        h.run_steps(2);
        let seen = seen.borrow();
        assert_eq!(seen.asked.last().map(String::as_str), Some("abc"));
        assert_eq!(seen.outcome, Some(Outcome::Run(0)));
    }

    #[test]
    fn the_arrows_move_and_wrap_around() {
        let (mut h, seen) = harness("abc");
        h.run_steps(3);
        h.key_press(Key::ArrowUp);
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(seen.borrow().outcome, Some(Outcome::Run(2)));
    }

    #[test]
    fn every_icon_the_spotlight_can_show_is_drawn() {
        let listed = [
            "ndl-search-symbolic",
            "ndl-bookmark-symbolic",
            "ndl-history-symbolic",
            "ndl-settings-symbolic",
            "ndl-plus-symbolic",
            "ndl-globe-symbolic",
            "ndl-sparkle-symbolic",
        ];
        let commands = brujula_core::commands::all().iter().map(|c| c.icon);
        for name in listed.into_iter().chain(commands) {
            assert!(icons::get(icon_name(name)).is_some(), "{name}");
        }
    }

    #[test]
    fn left_alone_it_stops_asking_for_frames() {
        let (mut h, _) = harness("abc");
        h.run_steps(3);
        let delay =
            |h: &Harness<'_>| h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(
            delay(&h) < std::time::Duration::from_secs(1),
            "the cursor blinks at first"
        );
        h.run_steps(80);
        assert_eq!(delay(&h), std::time::Duration::MAX);
    }

    #[test]
    fn escape_closes() {
        let (mut h, seen) = harness("abc");
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(2);
        assert_eq!(seen.borrow().outcome, Some(Outcome::Close));
    }

    #[test]
    fn a_click_runs_a_row_and_a_bookmark() {
        let (mut h, seen) = harness("abc");
        h.run_steps(3);
        h.get_by_label("fila 1 de abc").click();
        h.run_steps(2);
        assert_eq!(seen.borrow().outcome, Some(Outcome::Run(1)));

        let (mut h, seen) = harness("");
        h.run_steps(3);
        h.get_by_label("Marcador").click();
        h.run_steps(2);
        assert_eq!(seen.borrow().outcome, Some(Outcome::RunTile(0)));
    }

    #[test]
    fn a_click_outside_the_card_closes() {
        let (mut h, seen) = harness("abc");
        h.run_steps(3);
        for pressed in [true, false] {
            h.event(egui::Event::PointerMoved(pos2(20.0, 20.0)));
            h.event(egui::Event::PointerButton {
                pos: pos2(20.0, 20.0),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            h.run_steps(1);
        }
        assert_eq!(seen.borrow().outcome, Some(Outcome::Close));
    }
}

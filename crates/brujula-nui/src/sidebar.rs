// SPDX-License-Identifier: GPL-3.0-or-later
//! The sidebar: the bar and the address at its top, the essentials, the button of a new tab,
//! the tabs with their folders, and the spaces at the bottom. This is only the view: the browser says what there is each frame and carries out
//! what the person did.

use std::collections::HashMap;

use egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Key, LayerId, Modifiers,
    Order, Pos2, Rect, Response, Role, ScrollArea, Sense, Shadow, Stroke, StrokeKind,
    TextureHandle, Ui, UiBuilder, WidgetInfo,
};
use nodalia_theme::icons;

use crate::bottom::{self, Bottom, Places};
use crate::library::{self, Library};
use crate::look::{accent, Look};
use crate::top::{self, Top};

/// Space at each side of everything.
pub(crate) const MARGIN: f32 = 8.0;
/// A tab or a folder, and the gap to the next one.
const ROW: f32 = 38.0;
const ROW_GAP: f32 = 2.0;
/// One step of indentation for each folder around a row.
const STEP: f32 = 14.0;
/// A tile of the essentials, how many go on a line and the gap between lines.
const TILE: f32 = 42.0;
const TILES_PER_LINE: usize = 3;
const TILE_GAP: f32 = 6.0;
/// How long a new row takes to arrive, in seconds.
const ARRIVE: f64 = 0.18;

/// What an essential shows.
pub enum Face {
    /// The app's icon from the icon theme.
    App(TextureHandle),
    /// The site's own icon.
    Site(TextureHandle),
    /// A letter on a colour, while there is no icon.
    Letter(String, Color32),
}

pub struct Essential {
    pub id: u32,
    pub name: String,
    pub face: Face,
    /// Its page is in front.
    pub current: bool,
    /// Its page is open.
    pub open: bool,
}

/// Whether a tab makes noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sound {
    #[default]
    None,
    Playing,
    Muted,
}

#[derive(Default)]
pub struct Tab {
    pub id: u64,
    pub title: String,
    /// The name of a Nodalia Design icon, shown while there is no favicon.
    pub icon: String,
    pub favicon: Option<TextureHandle>,
    pub loading: bool,
    pub current: bool,
    pub pinned: bool,
    /// Pinned and on another page than the one it was pinned on.
    pub away: bool,
    pub sound: Sound,
    /// One of the two tabs shown side by side.
    pub split: bool,
    /// How many folders are around it: 0 for none.
    pub depth: usize,
}

pub struct Folder {
    pub id: u32,
    pub name: String,
    pub open: bool,
    /// It takes in tabs by a rule.
    pub smart: bool,
    pub count: usize,
    /// How many folders are around it: 0 for one at the top.
    pub depth: usize,
    pub tip: String,
}

/// A line of the list.
pub enum Entry {
    Tab(Tab),
    Folder(Folder),
}

/// What the sidebar shows.
#[derive(Default)]
pub struct Model {
    pub top: Top,
    pub bottom: Bottom,
    pub essentials: Vec<Essential>,
    pub entries: Vec<Entry>,
    /// The library, when it takes the place of the list.
    pub library: Option<library::Model>,
    /// Lay out the rows that are out of sight too: a screen reader reads them.
    pub every_row: bool,
}

/// What the person did. A position is where to open a menu, in points of the area.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Select(u64),
    Close(u64),
    Mute(u64),
    /// Back to the page it was pinned on.
    Home(u64),
    TabMenu(u64, Pos2),
    /// A tab dragged before or after another one.
    Move {
        tab: u64,
        onto: u64,
        after: bool,
    },
    Fold(u32),
    FolderMenu(u32, Pos2),
    NewTab,
    NewFolder(Rect),
    OpenEssential(u32),
    EssentialMenu(u32, Pos2),
    MoveEssential {
        id: u32,
        onto: u32,
        after: bool,
    },
    /// Escape: the keyboard goes back to the page.
    Leave,
    Back,
    Forward,
    /// Loads the page again, or stops it while it loads.
    Reload,
    /// The menu of the browser, to open under this button.
    Menu(Rect),
    /// The list of extensions, to open under this button.
    Extensions(Rect),
    ToggleSidebar,
    /// The address was pressed.
    Address,
    PageAction,
    Shield,
    Star,
    /// The empty space of the top was dragged.
    MoveWindow,
    TitleDoubleClick,
    TitleMiddleClick,
    TitleRightClick,
    Space(u32),
    /// Rename a space, pick its icon or remove it, under this button.
    SpaceMenu(u32, Rect),
    NewSpace,
    /// The notes of the space, to open on this button.
    Notes(Rect),
    Library,
    /// What was done in the library.
    InLibrary(library::Outcome),
    Assistant,
    /// The list of downloads, to open on this button.
    Downloads(Rect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Tab(u64),
    Essential(u32),
}

#[derive(Default)]
pub struct Sidebar {
    drag: Option<Drag>,
    /// When each tab on the list was first seen, to slide new ones in.
    seen: HashMap<u64, f64>,
    drawn: bool,
    current: Option<u64>,
    /// Where the list was scrolled to and how tall it was in the last frame.
    offset: f32,
    height: f32,
    /// Where each folder was drawn in the last frame, to open a popover on it.
    folders: HashMap<u32, Rect>,
    places: Places,
    library: Library,
}

/// The height of what is above the list, with `essentials` of them.
pub fn top_height(essentials: usize) -> f32 {
    top::HEIGHT + grid_height(essentials) + ROW
}

fn grid_height(essentials: usize) -> f32 {
    let lines = essentials.div_ceil(TILES_PER_LINE) as f32;
    if essentials == 0 {
        0.0
    } else {
        lines * TILE + (lines - 1.0) * TILE_GAP + MARGIN
    }
}

impl Sidebar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the row of a folder was drawn, if it was on screen.
    pub fn folder_rect(&self, id: u32) -> Option<Rect> {
        self.folders.get(&id).copied()
    }

    /// Where the button of a space was drawn.
    pub fn space_rect(&self, id: u32) -> Option<Rect> {
        self.places.space(id)
    }

    /// Where the button of the downloads was drawn.
    pub fn downloads_rect(&self) -> Option<Rect> {
        self.places.downloads
    }

    /// The library is about to take the place of the list, with `query` in its search.
    pub fn open_library(&mut self, query: &str) {
        self.library.open(query, true);
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look, model: &Model) -> Option<Outcome> {
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing = vec2(0.0, ROW_GAP);
        let mut outcome = None;
        self.folders.clear();

        if self.drag.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.drag = None;
        }
        // Escape with the keyboard here hands it back to the page. The library has its own.
        if model.library.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if let Some(id) = ui.ctx().memory(|m| m.focused()) {
                ui.ctx().memory_mut(|m| m.surrender_focus(id));
            }
            outcome = Some(Outcome::Leave);
        }

        outcome = top::ui(ui, look, area, &model.top).or(outcome);
        let grid = Rect::from_min_size(
            pos2(area.left() + MARGIN, area.top() + top::HEIGHT),
            vec2(
                (area.width() - 2.0 * MARGIN).max(0.0),
                grid_height(model.essentials.len()),
            ),
        );
        outcome = self
            .essentials(ui, look, grid, &model.essentials)
            .or(outcome);

        let row = Rect::from_min_size(pos2(grid.left(), grid.bottom()), vec2(grid.width(), ROW));
        outcome = new_tab_row(ui, look, row).or(outcome);

        let end = area.bottom() - bottom::height(area.width(), &model.bottom);
        let middle = Rect::from_min_max(
            pos2(area.left(), row.bottom() + 1.0),
            pos2(area.right(), end.max(row.bottom() + 1.0)),
        );
        if let Some(library) = &model.library {
            // Its rows are not the folders' nor the tabs'.
            self.drag = None;
            outcome = self
                .library
                .ui(ui, look, middle, library)
                .map(Outcome::InLibrary)
                .or(outcome);
        } else {
            outcome = self.list(ui, look, middle, model).or(outcome);
        }
        outcome = bottom::ui(ui, look, area, &model.bottom, &mut self.places).or(outcome);

        outcome = self.dragging(ui, look, model).or(outcome);
        self.drawn = true;
        outcome
    }

    fn essentials(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        grid: Rect,
        list: &[Essential],
    ) -> Option<Outcome> {
        let mut outcome = None;
        let cell =
            (grid.width() - (TILES_PER_LINE as f32 - 1.0) * TILE_GAP) / TILES_PER_LINE as f32;
        let side = TILE.min(cell);
        let mut over = None;
        for (i, essential) in list.iter().enumerate() {
            let (line, column) = (i / TILES_PER_LINE, i % TILES_PER_LINE);
            let center = pos2(
                grid.left() + column as f32 * (cell + TILE_GAP) + cell / 2.0,
                grid.top() + line as f32 * (TILE + TILE_GAP) + TILE / 2.0,
            );
            let at = Rect::from_center_size(center, vec2(side, side));
            let dragged = self.drag == Some(Drag::Essential(essential.id));
            let response = tile(ui, look, at, essential, self.drag.is_some(), dragged);
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.drag = Some(Drag::Essential(essential.id));
            }
            if ui.rect_contains_pointer(at) {
                over = Some((essential.id, at));
            }
            if self.drag.is_none() {
                if response.clicked() {
                    outcome = Some(Outcome::OpenEssential(essential.id));
                } else if response.secondary_clicked() {
                    let pos = response.interact_pointer_pos().unwrap_or(center);
                    outcome = Some(Outcome::EssentialMenu(essential.id, pos));
                }
                response.on_hover_text(essential.name.as_str());
            }
        }
        // Where a dragged tile would land, and the drop itself.
        if let (Some(Drag::Essential(dragged)), Some((onto, at))) = (self.drag, over) {
            if dragged != onto {
                let pointer = ui.input(|i| i.pointer.latest_pos());
                let after = pointer.is_some_and(|p| p.x > at.center().x);
                let x = if after { at.right() } else { at.left() };
                ui.painter().line_segment(
                    [pos2(x, at.top()), pos2(x, at.bottom())],
                    Stroke::new(3.0, look.accent),
                );
                if released(ui) {
                    outcome = Some(Outcome::MoveEssential {
                        id: dragged,
                        onto,
                        after,
                    });
                }
            }
        }
        outcome
    }

    fn list(&mut self, ui: &mut Ui, look: &Look, rect: Rect, model: &Model) -> Option<Outcome> {
        let entries = &model.entries;
        let now = ui.input(|i| i.time);
        // Which tabs are new, and which one has come to the front.
        let mut seen = HashMap::with_capacity(entries.len());
        let mut current = None;
        for (index, entry) in entries.iter().enumerate() {
            if let Entry::Tab(tab) = entry {
                let first = if self.drawn { now } else { now - ARRIVE };
                seen.insert(tab.id, *self.seen.get(&tab.id).unwrap_or(&first));
                if tab.current {
                    current = Some((tab.id, index));
                }
            }
        }
        self.seen = seen;

        let mut outcome = None;
        let mut over = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        // With the mouse, dragging moves tabs; with a finger it scrolls.
        let touching = ui.input(egui::InputState::any_touches);
        let mut scroll = ScrollArea::vertical()
            .id_salt("brujula-tabs")
            .auto_shrink([false, false])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: if touching {
                    egui::scroll_area::DragScroll::Always
                } else {
                    egui::scroll_area::DragScroll::Never
                },
                ..Default::default()
            });
        // A tab that comes to the front is brought into view.
        if let Some((id, index)) = current {
            if self.current != Some(id) && self.height > 0.0 {
                let top = index as f32 * (ROW + ROW_GAP);
                if top < self.offset {
                    scroll = scroll.vertical_scroll_offset(top);
                } else if top + ROW > self.offset + self.height {
                    scroll = scroll.vertical_scroll_offset(top + ROW - self.height);
                }
                self.current = Some(id);
            } else if self.height == 0.0 {
                ui.ctx().request_repaint();
            }
        }
        // Dragging near an end of the list scrolls it.
        let mut push = 0.0;
        if matches!(self.drag, Some(Drag::Tab(_))) {
            if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
                if p.y < rect.top() + 24.0 {
                    push = 6.0;
                } else if p.y > rect.bottom() - 24.0 {
                    push = -6.0;
                }
            }
        }
        let mut rows = |ui: &mut Ui, range: std::ops::Range<usize>| {
            if push != 0.0 {
                ui.scroll_with_delta(vec2(0.0, push));
                ui.ctx().request_repaint();
            }
            for index in range {
                let (line, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let line = line.shrink2(vec2(MARGIN, 0.0));
                match &entries[index] {
                    Entry::Tab(tab) => {
                        let age = now - self.seen.get(&tab.id).copied().unwrap_or(0.0);
                        let t = if look.still {
                            1.0
                        } else {
                            (age / ARRIVE).clamp(0.0, 1.0) as f32
                        };
                        if t < 1.0 {
                            ui.ctx().request_repaint();
                        }
                        let eased = 1.0 - (1.0 - t).powi(3);
                        // A tab in a folder inside folders starts where its folder does.
                        let mut line = line.translate(vec2(-12.0 * (1.0 - eased), 0.0));
                        line.min.x += STEP * tab.depth.saturating_sub(1) as f32;
                        outcome = self.tab(ui, look, line, tab, eased).or(outcome.take());
                        if ui.rect_contains_pointer(line) {
                            over = Some((tab.id, line));
                        }
                    }
                    Entry::Folder(folder) => {
                        let mut line = line;
                        line.min.x += STEP * folder.depth as f32;
                        self.folders.insert(folder.id, line);
                        outcome = self.folder(ui, look, line, folder).or(outcome.take());
                    }
                }
            }
        };
        let output = if model.every_row {
            scroll.show(&mut child, |ui| rows(ui, 0..entries.len()))
        } else {
            scroll.show_rows(&mut child, ROW, entries.len(), rows)
        };
        self.offset = output.state.clamped_offset().y;
        self.height = output.inner_rect.height();

        if let (Some(Drag::Tab(dragged)), Some((onto, at))) = (self.drag, over) {
            if dragged != onto {
                let pointer = ui.input(|i| i.pointer.latest_pos());
                let after = pointer.is_some_and(|p| p.y > at.center().y);
                let y = if after { at.bottom() } else { at.top() };
                child.painter().line_segment(
                    [pos2(at.left() + 6.0, y), pos2(at.right() - 6.0, y)],
                    Stroke::new(2.0, look.accent),
                );
                if released(ui) {
                    outcome = Some(Outcome::Move {
                        tab: dragged,
                        onto,
                        after,
                    });
                }
            }
        }
        outcome
    }

    fn tab(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        rect: Rect,
        tab: &Tab,
        arrived: f32,
    ) -> Option<Outcome> {
        let id = Id::unique(("brujula-tab", tab.id));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let spoken = spoken(tab);
        response.widget_info(|| {
            WidgetInfo::selected(Role::ListBoxOption, true, tab.current, spoken.as_str())
        });
        if response.drag_started_by(egui::PointerButton::Primary)
            && !ui.input(egui::InputState::any_touches)
        {
            self.drag = Some(Drag::Tab(tab.id));
        }
        let hovered = self.drag.is_none() && ui.rect_contains_pointer(rect);
        let dim = arrived
            * if self.drag == Some(Drag::Tab(tab.id)) {
                0.5
            } else {
                1.0
            };
        let radius = CornerRadius::same(11);
        if tab.current {
            ui.painter().add(
                Shadow {
                    offset: [0, 1],
                    blur: 3,
                    spread: 0,
                    color: Color32::from_black_alpha(if look.dark { 60 } else { 24 }),
                }
                .as_shape(rect, radius),
            );
            ui.painter().rect(
                rect,
                radius,
                look.raised.gamma_multiply(dim),
                Stroke::new(1.0, look.ink.gamma_multiply(0.06)),
                StrokeKind::Outside,
            );
        } else if hovered {
            ui.painter()
                .rect_filled(rect, radius, look.ink.gamma_multiply(0.05));
        }
        if tab.split {
            let bar =
                Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(3.0, rect.height() - 16.0));
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), look.accent);
        }
        if response.has_focus() {
            focus_ring(ui, look, rect, radius);
        }

        let left = rect.left() + 12.0 + if tab.depth > 0 { STEP } else { 0.0 };
        let at = Rect::from_center_size(pos2(left + 8.0, rect.center().y), vec2(16.0, 16.0));
        if tab.loading {
            spinner(ui, look, at);
        } else if let Some(texture) = &tab.favicon {
            picture(ui, at, texture, dim);
        } else {
            icon(
                ui,
                at.shrink(1.0),
                &tab.icon,
                look.quiet.gamma_multiply(dim),
            );
        }

        // What sits at the end of the row, from the right.
        let mut outcome = None;
        let mut right = rect.right() - 6.0;
        if !tab.pinned {
            let at = button_at(right, rect);
            right = at.left() - 4.0;
            let close = ui.interact(at, id.with("close"), Sense::click());
            close.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, format!("Cerrar {}", tab.title))
            });
            // Shown on the tab in front and under the pointer; its room is always kept.
            if tab.current || hovered || close.has_focus() {
                small_button(ui, look, at, &close, "close", look.ink);
            }
            if close.on_hover_text("Cerrar pestaña").clicked() {
                outcome = Some(Outcome::Close(tab.id));
            }
        }
        if tab.away {
            let at = button_at(right, rect);
            right = at.left() - 4.0;
            let home = ui.interact(at, id.with("home"), Sense::click());
            home.widget_info(|| {
                WidgetInfo::labeled(Role::Button, true, "Volver a la página anclada")
            });
            small_button(ui, look, at, &home, "home", look.ink);
            if home.on_hover_text("Volver a la página anclada").clicked() {
                outcome = Some(Outcome::Home(tab.id));
            }
        }
        if tab.pinned {
            let at = Rect::from_center_size(pos2(right - 8.0, rect.center().y), vec2(14.0, 14.0));
            right = at.left() - 6.0;
            icon(ui, at, "pin", look.quiet.gamma_multiply(dim));
        }
        if tab.sound != Sound::None {
            let at = button_at(right, rect);
            right = at.left() - 4.0;
            let (name, label) = match tab.sound {
                Sound::Muted => ("mute", "Dar sonido a la pestaña"),
                _ => ("volume", "Silenciar la pestaña"),
            };
            let sound = ui.interact(at, id.with("sound"), Sense::click());
            sound.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
            small_button(ui, look, at, &sound, name, look.quiet);
            if sound.on_hover_text(label).clicked() {
                outcome = Some(Outcome::Mute(tab.id));
            }
        }

        let (font, ink) = if tab.current {
            (look.strong(12.5), look.ink)
        } else {
            (look.medium(12.5), look.quiet)
        };
        let text_left = left + 24.0;
        line(
            ui,
            pos2(text_left, rect.center().y),
            (right - text_left).max(0.0),
            &tab.title,
            font,
            ink.gamma_multiply(dim),
        );

        if self.drag.is_none() {
            if response.clicked() {
                outcome = outcome.or(Some(Outcome::Select(tab.id)));
            } else if response.middle_clicked() {
                outcome = Some(Outcome::Close(tab.id));
            } else if response.secondary_clicked() {
                let pos = response.interact_pointer_pos().unwrap_or(rect.center());
                outcome = Some(Outcome::TabMenu(tab.id, pos));
            }
            response.on_hover_text(tab.title.as_str());
        }
        outcome
    }

    fn folder(&self, ui: &mut Ui, look: &Look, rect: Rect, folder: &Folder) -> Option<Outcome> {
        let id = Id::unique(("brujula-folder", folder.id));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(
                Role::Button,
                true,
                format!(
                    "Carpeta {}, {}, {} pestañas",
                    folder.name,
                    if folder.open { "abierta" } else { "plegada" },
                    folder.count
                ),
            )
        });
        let radius = CornerRadius::same(11);
        if self.drag.is_none() && response.hovered() {
            ui.painter()
                .rect_filled(rect, radius, look.ink.gamma_multiply(0.05));
        }
        if response.has_focus() {
            focus_ring(ui, look, rect, radius);
        }
        let left = rect.left() + 12.0;
        let y = rect.center().y;
        let chevron = if folder.open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        icon(
            ui,
            Rect::from_center_size(pos2(left + 6.0, y), vec2(12.0, 12.0)),
            chevron,
            look.quiet,
        );
        icon(
            ui,
            Rect::from_center_size(pos2(left + 28.0, y), vec2(16.0, 16.0)),
            if folder.smart { "filter" } else { "folder" },
            look.quiet,
        );
        let mut right = rect.right() - 10.0;
        if folder.count > 0 {
            let drawn = ui.painter().text(
                pos2(right, y),
                Align2::RIGHT_CENTER,
                folder.count,
                look.regular(12.0),
                look.faint,
            );
            right = drawn.left() - 8.0;
        }
        line(
            ui,
            pos2(left + 44.0, y),
            (right - left - 44.0).max(0.0),
            &folder.name,
            look.strong(12.5),
            look.quiet,
        );
        let mut outcome = None;
        if response.clicked() {
            outcome = Some(Outcome::Fold(folder.id));
        } else if response.secondary_clicked() {
            let pos = response.interact_pointer_pos().unwrap_or(rect.center());
            outcome = Some(Outcome::FolderMenu(folder.id, pos));
        }
        response.on_hover_text(folder.tip.as_str());
        outcome
    }

    /// What follows the pointer while something is dragged.
    fn dragging(&mut self, ui: &mut Ui, look: &Look, model: &Model) -> Option<Outcome> {
        let drag = self.drag?;
        let (down, pointer) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
        if !down {
            self.drag = None;
            ui.ctx().request_repaint();
            return None;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let (Drag::Tab(id), Some(pointer)) = (drag, pointer) else {
            return None;
        };
        let title = model.entries.iter().find_map(|e| match e {
            Entry::Tab(t) if t.id == id => Some(t.title.as_str()),
            _ => None,
        })?;
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Tooltip, Id::unique("brujula-ghost")));
        let at = Rect::from_min_size(
            pointer + vec2(10.0, 6.0),
            vec2((ui.max_rect().width() - 4.0 * MARGIN).max(80.0), 30.0),
        );
        painter.rect(
            at,
            CornerRadius::same(9),
            look.raised.gamma_multiply(0.95),
            Stroke::new(1.0, look.line),
            StrokeKind::Inside,
        );
        let mut job = one_line(title, look.medium(12.5), look.ink, at.width() - 20.0);
        job.break_on_newline = false;
        let galley = painter.layout_job(job);
        painter.galley(
            pos2(at.left() + 10.0, at.center().y - galley.size().y / 2.0),
            galley,
            look.ink,
        );
        None
    }
}

/// The square of an essential, in the grid of the sidebar or in the column of the tabs on top.
/// `dragging` says a tile is being dragged, `this` that it is this one.
pub(crate) fn tile(
    ui: &mut Ui,
    look: &Look,
    at: Rect,
    essential: &Essential,
    dragging: bool,
    this: bool,
) -> Response {
    let side = at.width();
    let center = at.center();
    let id = Id::unique(("brujula-essential", essential.id));
    let response = ui.interact(at, id, Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::selected(
            Role::Button,
            true,
            essential.current,
            essential.name.as_str(),
        )
    });

    let hover = response.hovered() && !dragging;
    let lift = if look.still {
        0.0
    } else {
        ui.ctx()
            .animate_bool_with_time(id.with("lift"), hover, 0.14)
    };
    let shown = Rect::from_center_size(center - vec2(0.0, lift), at.size() * (1.0 + 0.04 * lift));
    let dim = if this { 0.5 } else { 1.0 };
    let fill = if essential.current {
        look.accent_soft
    } else {
        look.ink.gamma_multiply(if hover { 0.16 } else { 0.08 })
    };
    let radius = CornerRadius::same(12);
    ui.painter()
        .rect_filled(shown, radius, fill.gamma_multiply(dim));
    match &essential.face {
        Face::App(texture) => picture(ui, shown.shrink((side - 28.0) / 2.0), texture, dim),
        Face::Site(texture) => picture(ui, shown.shrink((side - 24.0) / 2.0), texture, dim),
        Face::Letter(letter, color) => {
            ui.painter()
                .rect_filled(shown, radius, color.gamma_multiply(dim));
            ui.painter().text(
                shown.center(),
                Align2::CENTER_CENTER,
                letter,
                look.strong(15.0),
                Color32::WHITE,
            );
        }
    }
    if essential.open {
        let ink = match essential.face {
            Face::Letter(..) => Color32::WHITE,
            _ => look.ink,
        };
        ui.painter().circle_filled(
            pos2(shown.center().x, shown.bottom() - 4.0),
            2.0,
            ink.gamma_multiply(0.55),
        );
    }
    if response.has_focus() {
        focus_ring(ui, look, shown, radius);
    }
    response
}

/// The primary button was let go in this frame.
pub(crate) fn released(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.primary_released())
}

/// What a screen reader is told about a tab.
fn spoken(tab: &Tab) -> String {
    let mut text = tab.title.clone();
    for (yes, word) in [
        (tab.pinned, "anclada"),
        (tab.loading, "cargando"),
        (tab.sound == Sound::Playing, "con sonido"),
        (tab.sound == Sound::Muted, "silenciada"),
    ] {
        if yes {
            text.push_str(", ");
            text.push_str(word);
        }
    }
    text
}

fn new_tab_row(ui: &mut Ui, look: &Look, rect: Rect) -> Option<Outcome> {
    let folder =
        Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(28.0, 28.0));
    let wide = Rect::from_min_max(rect.min, pos2(folder.left() - 2.0, rect.bottom()));
    let response = ui.interact(wide, Id::unique("brujula-new-tab"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Nueva pestaña"));
    let radius = CornerRadius::same(11);
    if response.hovered() {
        ui.painter()
            .rect_filled(wide, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, wide, radius);
    }
    let y = rect.center().y;
    icon(
        ui,
        Rect::from_center_size(pos2(rect.left() + 20.0, y), vec2(16.0, 16.0)),
        "plus",
        look.ink,
    );
    line(
        ui,
        pos2(rect.left() + 36.0, y),
        (wide.right() - rect.left() - 40.0).max(0.0),
        "Nueva pestaña",
        look.medium(12.5),
        look.ink,
    );
    let mut outcome = None;
    if response.on_hover_text("Nueva pestaña (Ctrl+T)").clicked() {
        outcome = Some(Outcome::NewTab);
    }
    let make = ui.interact(folder, Id::unique("brujula-new-folder"), Sense::click());
    make.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Nueva carpeta"));
    small_button(ui, look, folder, &make, "folder-plus", look.ink);
    if make.on_hover_text("Nueva carpeta").clicked() {
        outcome = Some(Outcome::NewFolder(folder));
    }
    outcome
}

/// The square of a button of a row, ending at `right`.
fn button_at(right: f32, row: Rect) -> Rect {
    Rect::from_center_size(pos2(right - 12.0, row.center().y), vec2(24.0, 24.0))
}

pub(crate) fn small_button(
    ui: &Ui,
    look: &Look,
    at: Rect,
    response: &Response,
    name: &str,
    ink: Color32,
) {
    if response.hovered() {
        ui.painter().rect_filled(
            at,
            CornerRadius::same(12),
            Color32::from_rgba_unmultiplied(127, 127, 127, 64),
        );
    }
    if response.has_focus() {
        focus_ring(ui, look, at, CornerRadius::same(12));
    }
    icon(ui, at.shrink(5.0), name, ink);
}

pub(crate) fn focus_ring(ui: &Ui, look: &Look, rect: Rect, radius: CornerRadius) {
    // Only while the keyboard is in the sidebar, not while it is on the page.
    if !ui.input(|i| i.focused) {
        return;
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, look.accent),
        StrokeKind::Inside,
    );
}

pub(crate) fn icon(ui: &Ui, at: Rect, name: &str, ink: Color32) {
    if let Some(icon) = icons::get(name).or_else(|| icons::get("globe")) {
        icons::suite::paint_tool(ui.painter(), at, icon, ink, accent(ui.ctx()));
    }
}

/// The arc that turns while a page loads; it stands still where movement is not wanted.
pub(crate) fn spinner(ui: &Ui, look: &Look, at: Rect) {
    let start = if look.still {
        0.0
    } else {
        ui.ctx().request_repaint();
        (ui.input(|i| i.time) % 1.0) as f32 * std::f32::consts::TAU
    };
    let radius = at.width() / 2.0 - 1.5;
    let points: Vec<Pos2> = (0..=20)
        .map(|i| {
            let angle = start + i as f32 / 20.0 * 4.4;
            at.center() + radius * vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2.0, look.accent)));
}

pub(crate) fn one_line(text: &str, font: FontId, ink: Color32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.replace('\n', " "), TextFormat::simple(font, ink));
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job
}

/// One line of text centred on `left.y`, cut with an ellipsis at `width`.
pub(crate) fn line(ui: &Ui, left: Pos2, width: f32, text: &str, font: FontId, ink: Color32) {
    let galley = ui.painter().layout_job(one_line(text, font, ink, width));
    let at = pos2(left.x, left.y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
}

pub(crate) fn picture(ui: &Ui, at: Rect, texture: &TextureHandle, dim: f32) {
    let size = texture.size_vec2();
    let scale = (at.width() / size.x).min(at.height() / size.y);
    let fitted = Rect::from_center_size(at.center(), size * scale);
    ui.painter().image(
        texture.id(),
        fitted,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE.gamma_multiply(dim),
    );
}

#[cfg(test)]
mod tests;

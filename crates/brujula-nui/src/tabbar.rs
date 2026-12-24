// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout with the tabs on top: the bar with the address, which is the title bar of the
//! window too, the row of tabs under it, and the column of essentials beside the page.

use egui::style::ScrollAnimation;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, Id, Key, Modifiers, PointerButton, Rect, Response,
    Role, ScrollArea, Sense, Shadow, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};

use crate::floating::{self, BETWEEN, ROUND};
use crate::look::Look;
use crate::sidebar::{
    self, focus_ring, icon, line, picture, released, small_button, spinner, Essential, Sound, Tab,
};
use crate::top::{self, Top};

/// The row of the address and the row of the tabs under it.
const BAR: f32 = 60.0;
pub const HEIGHT: f32 = BAR + 40.0;
/// A button of the bar, and the step from one to the next.
const BUTTON: f32 = 32.0;
const STEP: f32 = 40.0;
/// The space at the right of the window's buttons.
const EDGE: f32 = 14.0;
/// A tab: its height, the widths it shrinks between, and the gap to the next.
const CHIP: f32 = 32.0;
const NARROWEST: f32 = 128.0;
const WIDEST: f32 = 220.0;
const PINNED: f32 = 40.0;
const GAP: f32 = 4.0;
/// A tile of the column, the gap under it and the room around them all.
const TILE: f32 = 38.0;
const TILE_GAP: f32 = 6.0;
const RAIL_MARGIN: f32 = 2.0;

/// What to say about what is under the pointer, and where that is. The window shows it: a tip
/// drawn here would cover the address or the window's buttons, or not fit in the column.
#[derive(Debug, Clone, PartialEq)]
pub struct Tip {
    pub text: String,
    pub at: Rect,
}

impl Tip {
    pub(crate) fn over(response: &Response, text: &str) -> Option<Self> {
        response.hovered().then(|| Self {
            text: text.to_owned(),
            at: response.rect,
        })
    }
}

/// What the bar shows.
#[derive(Default)]
pub struct Model {
    /// Its `sidebar` is not used: there is none in this layout.
    pub top: Top,
    pub tabs: Vec<Tab>,
    pub assistant: bool,
    pub maximized: bool,
}

/// What the person did.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Something the sidebar does too.
    Do(sidebar::Outcome),
    /// The library, to open under this button.
    Library(Rect),
    Minimize,
    Maximize,
    CloseWindow,
}

#[derive(Default)]
pub struct TabBar {
    /// The tab in front in the last frame: a new one is scrolled into view.
    current: Option<u64>,
    library: Option<Rect>,
    downloads: Option<Rect>,
    tip: Option<Tip>,
}

impl TabBar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the button of the library was drawn.
    pub fn library_rect(&self) -> Option<Rect> {
        self.library
    }

    /// What to say about what is under the pointer in the row of tabs.
    pub fn tip(&self) -> Option<&Tip> {
        self.tip.as_ref()
    }

    /// Where the button of the downloads was drawn.
    pub fn downloads_rect(&self) -> Option<Rect> {
        self.downloads
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look, model: &Model) -> Option<Outcome> {
        let area = ui.max_rect();
        let mut outcome = None;
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if let Some(id) = ui.ctx().memory(|m| m.focused()) {
                ui.ctx().memory_mut(|m| m.surrender_focus(id));
            }
            outcome = Some(Outcome::Do(sidebar::Outcome::Leave));
        }
        let bar = Rect::from_min_size(area.min, vec2(area.width(), BAR));
        outcome = title(ui, bar).map(Outcome::Do).or(outcome);
        outcome = self.bar(ui, look, bar, model).or(outcome);
        let row = Rect::from_min_max(pos2(area.left(), bar.bottom()), area.max);
        self.tabs(ui, look, row, &model.tabs).or(outcome)
    }

    /// The row of the address: moving through pages, the field, what can be done with the page
    /// and with the browser, and the window's buttons.
    fn bar(&mut self, ui: &mut Ui, look: &Look, bar: Rect, model: &Model) -> Option<Outcome> {
        use sidebar::Outcome as Do;
        let top = &model.top;
        let y = bar.center().y;
        let square = |x: f32| Rect::from_center_size(pos2(x, y), vec2(BUTTON, BUTTON));
        let off = look.ink.lerp_to_gamma(look.raised, 0.55);
        let ink = |on: bool| if on { look.ink } else { off };
        let mut outcome = None;

        let (tip, name) = if top.loading {
            ("Detener (Ctrl+R)", "stop")
        } else {
            ("Recargar (Ctrl+R)", "refresh")
        };
        for (i, key, tip, name, enabled, then) in [
            (
                0.0,
                "back",
                "Atrás (Alt+←)",
                "arrow-left",
                top.back,
                Do::Back,
            ),
            (
                1.0,
                "forward",
                "Adelante (Alt+→)",
                "arrow-right",
                top.forward,
                Do::Forward,
            ),
            (2.0, "reload", tip, name, true, Do::Reload),
        ] {
            let at = square(bar.left() + 32.0 + 44.0 * i);
            if top::button(ui, look, at, key, tip, name, ink(enabled), enabled).clicked() {
                outcome = Some(Outcome::Do(then));
            }
        }

        // The window's buttons, at the end.
        let round = |i: f32| {
            let x = bar.right() - EDGE - ROUND / 2.0 - i * (ROUND + BETWEEN);
            Rect::from_center_size(pos2(x, y), vec2(ROUND, ROUND))
        };
        let middle = if model.maximized {
            ("Restaurar", "window-restore")
        } else {
            ("Maximizar", "window-maximize")
        };
        for (i, what, look_of, then) in [
            (
                2.0,
                ("Minimizar", "window-minimize"),
                floating::Outcome::Minimize,
                Outcome::Minimize,
            ),
            (1.0, middle, floating::Outcome::Maximize, Outcome::Maximize),
            (
                0.0,
                ("Cerrar", "window-close"),
                floating::Outcome::Close,
                Outcome::CloseWindow,
            ),
        ] {
            if floating::round(ui, look, round(i), what, look_of).is_some() {
                outcome = Some(then);
            }
        }

        // What can be done, from the right, before them.
        let mut x = round(2.0).left() - 12.0 - BUTTON / 2.0;
        let mut next = || {
            let at = square(x);
            x -= STEP;
            at
        };
        let menu = next();
        if top::button(ui, look, menu, "menu", "Menú", "menu", look.ink, true).clicked() {
            outcome = Some(Outcome::Do(Do::Menu(menu)));
        }
        let library = next();
        self.library = Some(library);
        let tip = "Biblioteca (Ctrl+H)";
        if top::button(ui, look, library, "library", tip, "history", look.ink, true).clicked() {
            outcome = Some(Outcome::Library(library));
        }
        if model.assistant {
            let at = next();
            let tip = "Asistente de IA (Ctrl+Mayús+A)";
            if top::button(ui, look, at, "assistant", tip, "sparkle", look.ink, true).clicked() {
                outcome = Some(Outcome::Do(Do::Assistant));
            }
        }
        let downloads = next();
        self.downloads = Some(downloads);
        let tip = "Descargas";
        if top::button(
            ui,
            look,
            downloads,
            "downloads",
            tip,
            "import",
            look.ink,
            true,
        )
        .clicked()
        {
            outcome = Some(Outcome::Do(Do::Downloads(downloads)));
        }
        let lit = |on: bool| if on { look.accent } else { look.ink };
        if let Some(shield) = &top.shield {
            let response = top::switch(
                ui,
                look,
                next(),
                "shield",
                &shield.tip,
                shield.icon,
                lit(shield.on),
                shield.on,
            );
            if response.clicked() {
                outcome = Some(Outcome::Do(Do::Shield));
            }
        }
        if top.extensions {
            let at = next();
            let tip = "Extensiones";
            if top::button(ui, look, at, "ext", tip, "blocks", look.ink, true).clicked() {
                outcome = Some(Outcome::Do(Do::Extensions(at)));
            }
        }
        if let Some(star) = &top.star {
            let response = top::switch(
                ui,
                look,
                next(),
                "star",
                &star.tip,
                star.icon,
                lit(star.on),
                star.on,
            );
            if response.clicked() {
                outcome = Some(Outcome::Do(Do::Star));
            }
        }
        if let Some(page) = &top.page {
            let at = next();
            if top::button(
                ui,
                look,
                at,
                "page",
                &page.tip,
                page.icon,
                lit(page.on),
                true,
            )
            .clicked()
            {
                outcome = Some(Outcome::Do(Do::PageAction));
            }
        }

        // The address takes what is left between the two sides.
        let left = bar.left() + 144.0;
        let right = x + BUTTON / 2.0 + STEP - 8.0 - BUTTON;
        let field = Rect::from_min_max(pos2(left, y - 20.0), pos2(right.max(left), y + 20.0));
        let alone = Top {
            address: top.address.clone(),
            mark: top.mark,
            ..Top::default()
        };
        top::address(ui, look, field, &alone)
            .map(Outcome::Do)
            .or(outcome)
    }

    fn tabs(&mut self, ui: &mut Ui, look: &Look, row: Rect, tabs: &[Tab]) -> Option<Outcome> {
        let mut outcome = None;
        let y = row.top() + CHIP / 2.0;
        let plus = Rect::from_center_size(pos2(row.right() - 24.0, y), vec2(CHIP, CHIP));
        let tip = "Nueva pestaña (Ctrl+T)";
        let response = top::quiet_button(ui, look, plus, "new-tab", tip, "plus", look.ink, true);
        self.tip = Tip::over(&response, tip);
        if response.clicked() {
            outcome = Some(Outcome::Do(sidebar::Outcome::NewTab));
        }

        // Room above and below for the card of the tab in front and its shadow.
        let view = Rect::from_min_max(
            pos2(row.left() + 8.0, row.top() - 2.0),
            pos2(plus.left() - GAP, row.top() + CHIP + 4.0),
        );
        let pinned = tabs.iter().filter(|t| t.pinned).count();
        let loose = tabs.len() - pinned;
        let taken = pinned as f32 * PINNED + tabs.len().saturating_sub(1) as f32 * GAP;
        let wide = ((view.width() - taken) / loose.max(1) as f32).clamp(NARROWEST, WIDEST);

        let current = tabs.iter().find(|t| t.current).map(|t| t.id);
        let arrived = current != self.current;
        self.current = current;

        let mut child = ui.new_child(UiBuilder::new().max_rect(view));
        child.set_clip_rect(view.intersect(ui.clip_rect()));
        // The wheel of a mouse moves along the row.
        child.style_mut().always_scroll_the_only_direction = true;
        child.spacing_mut().item_spacing = vec2(GAP, 0.0);
        ScrollArea::horizontal()
            .id_salt("brujula-chips")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.horizontal(|ui| {
                    for tab in tabs {
                        let width = if tab.pinned { PINNED } else { wide };
                        let (space, _) =
                            ui.allocate_exact_size(vec2(width, CHIP + 4.0), Sense::hover());
                        let at = Rect::from_min_size(
                            pos2(space.left(), space.top() + 2.0),
                            vec2(width, CHIP),
                        );
                        if arrived && tab.current {
                            let how = if look.still {
                                ScrollAnimation::none()
                            } else {
                                ScrollAnimation::default()
                            };
                            ui.scroll_to_rect_animation(at, None::<Align>, how);
                        }
                        outcome = chip(ui, look, at, tab, &mut self.tip)
                            .map(Outcome::Do)
                            .or(outcome.take());
                    }
                });
            });
        outcome
    }
}

/// The empty space of the bar is the title bar of the window. It is not reached with Tab.
fn title(ui: &mut Ui, bar: Rect) -> Option<sidebar::Outcome> {
    let title = ui.interact(
        bar,
        Id::unique("brujula-tabbar-title"),
        Sense::CLICK | Sense::DRAG,
    );
    let mut outcome = None;
    if title.drag_started_by(PointerButton::Primary) {
        outcome = Some(sidebar::Outcome::MoveWindow);
    }
    if title.double_clicked() {
        outcome = Some(sidebar::Outcome::TitleDoubleClick);
    }
    if title.middle_clicked() {
        outcome = Some(sidebar::Outcome::TitleMiddleClick);
    }
    if title.secondary_clicked() {
        outcome = Some(sidebar::Outcome::TitleRightClick);
    }
    outcome
}

/// One tab. A pinned one is only its icon.
fn chip(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    tab: &Tab,
    tip: &mut Option<Tip>,
) -> Option<sidebar::Outcome> {
    use sidebar::Outcome as Do;
    let id = Id::unique(("brujula-chip", tab.id));
    let response = ui.interact(rect, id, Sense::click());
    let said = if tab.pinned {
        format!("{}, anclada", tab.title)
    } else {
        tab.title.clone()
    };
    response.widget_info(|| {
        WidgetInfo::selected(Role::ListBoxOption, true, tab.current, said.as_str())
    });
    let hovered = ui.rect_contains_pointer(rect);
    let radius = CornerRadius::same(10);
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
            look.raised,
            Stroke::new(1.0, look.ink.gamma_multiply(0.06)),
            StrokeKind::Outside,
        );
    } else if hovered {
        ui.painter()
            .rect_filled(rect, radius, look.ink.gamma_multiply(0.07));
    }
    if response.has_focus() {
        focus_ring(ui, look, rect, radius);
    }

    let y = rect.center().y;
    let x = if tab.pinned {
        rect.center().x
    } else {
        rect.left() + 20.0
    };
    let at = Rect::from_center_size(pos2(x, y), vec2(16.0, 16.0));
    if tab.loading {
        spinner(ui, look, at);
    } else if let Some(texture) = &tab.favicon {
        picture(ui, at, texture, 1.0);
    } else {
        icon(ui, at.shrink(1.0), &tab.icon, look.quiet);
    }

    let mut outcome = None;
    let mut over = None;
    if !tab.pinned {
        let mut right = rect.right() - 4.0;
        let button = |right: f32| Rect::from_center_size(pos2(right - 12.0, y), vec2(24.0, 24.0));
        let at = button(right);
        right = at.left() - 2.0;
        let close = ui.interact(at, id.with("close"), Sense::click());
        close.widget_info(|| {
            WidgetInfo::labeled(Role::Button, true, format!("Cerrar {}", tab.title))
        });
        // Shown on the tab in front and under the pointer; its room is always kept.
        if tab.current || hovered || close.has_focus() {
            small_button(ui, look, at, &close, "close", look.ink);
        }
        over = Tip::over(&close, "Cerrar pestaña");
        if close.clicked() {
            outcome = Some(Do::Close(tab.id));
        }
        if tab.sound != Sound::None {
            let at = button(right);
            right = at.left() - 2.0;
            let (name, label) = match tab.sound {
                Sound::Muted => ("mute", "Dar sonido a la pestaña"),
                _ => ("volume", "Silenciar la pestaña"),
            };
            let sound = ui.interact(at, id.with("sound"), Sense::click());
            sound.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
            small_button(ui, look, at, &sound, name, look.quiet);
            over = over.or_else(|| Tip::over(&sound, label));
            if sound.clicked() {
                outcome = Some(Do::Mute(tab.id));
            }
        }
        let (font, ink) = if tab.current {
            (look.strong(12.5), look.ink)
        } else {
            (look.medium(12.5), look.quiet)
        };
        let left = rect.left() + 36.0;
        line(
            ui,
            pos2(left, y),
            (right - left - 2.0).max(0.0),
            &tab.title,
            font,
            ink,
        );
    }

    if response.clicked() {
        outcome = outcome.or(Some(Do::Select(tab.id)));
    } else if response.middle_clicked() {
        outcome = Some(Do::Close(tab.id));
    } else if response.secondary_clicked() {
        let pos = response.interact_pointer_pos().unwrap_or(rect.center());
        outcome = Some(Do::TabMenu(tab.id, pos));
    }
    // What is in the tab before the tab itself.
    let over = over.or_else(|| Tip::over(&response, &tab.title));
    if over.is_some() {
        *tip = over;
    }
    outcome
}

/// The column of essentials beside the page.
#[derive(Default)]
pub struct Rail {
    drag: Option<u32>,
    tip: Option<Tip>,
}

/// The size of the column with `essentials` of them.
pub fn rail_size(essentials: usize) -> Vec2 {
    let tiles = essentials as f32;
    let height = tiles * TILE + (tiles - 1.0).max(0.0) * TILE_GAP;
    vec2(TILE + 2.0 * RAIL_MARGIN, height + 2.0 * RAIL_MARGIN)
}

impl Rail {
    pub fn new() -> Self {
        Self::default()
    }

    /// The name of the tile under the pointer.
    pub fn tip(&self) -> Option<&Tip> {
        self.tip.as_ref()
    }

    pub fn ui(&mut self, ui: &mut Ui, look: &Look, list: &[Essential]) -> Option<sidebar::Outcome> {
        use sidebar::Outcome as Do;
        let area = ui.max_rect();
        if self.drag.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.drag = None;
        }
        self.tip = None;
        let mut outcome = None;
        let mut over = None;
        for (i, essential) in list.iter().enumerate() {
            let at = Rect::from_min_size(
                pos2(
                    area.left() + RAIL_MARGIN,
                    area.top() + RAIL_MARGIN + i as f32 * (TILE + TILE_GAP),
                ),
                vec2(TILE, TILE),
            );
            let dragged = self.drag == Some(essential.id);
            let response = sidebar::tile(ui, look, at, essential, self.drag.is_some(), dragged);
            if response.drag_started_by(PointerButton::Primary) {
                self.drag = Some(essential.id);
            }
            if ui.rect_contains_pointer(at) {
                over = Some((essential.id, at));
            }
            if self.drag.is_none() {
                self.tip = self
                    .tip
                    .take()
                    .or_else(|| Tip::over(&response, &essential.name));
                if response.clicked() {
                    outcome = Some(Do::OpenEssential(essential.id));
                } else if response.secondary_clicked() {
                    let pos = response.interact_pointer_pos().unwrap_or(at.center());
                    outcome = Some(Do::EssentialMenu(essential.id, pos));
                }
            }
        }
        // Where a dragged tile would land, and the drop itself.
        if let (Some(dragged), Some((onto, at))) = (self.drag, over) {
            if dragged != onto {
                let pointer = ui.input(|i| i.pointer.latest_pos());
                let after = pointer.is_some_and(|p| p.y > at.center().y);
                let y = if after { at.bottom() } else { at.top() };
                ui.painter().line_segment(
                    [pos2(at.left(), y), pos2(at.right(), y)],
                    Stroke::new(3.0, look.accent),
                );
                if released(ui) {
                    outcome = Some(Do::MoveEssential {
                        id: dragged,
                        onto,
                        after,
                    });
                }
            }
        }
        if self.drag.is_some() {
            if ui.input(|i| i.pointer.primary_down()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else {
                self.drag = None;
                ui.ctx().request_repaint();
            }
        }
        outcome
    }
}

#[cfg(test)]
mod tests;

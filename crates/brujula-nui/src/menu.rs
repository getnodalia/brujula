// SPDX-License-Identifier: GPL-3.0-or-later
//! A menu: what can be done, one under another, with submenus that take its place and a way
//! back. The browser says what is in it and carries out what is chosen.

use egui::{
    pos2, vec2, Align, Align2, CornerRadius, Event, EventFilter, Id, Key, Rect, Role, ScrollArea,
    Sense, Stroke, Ui, Vec2, WidgetInfo,
};

use crate::look::Look;
use crate::sidebar::{icon, line};

const ROW: f32 = 30.0;
const RULE: f32 = 9.0;
/// Around the rows.
const PAD: f32 = 6.0;
const INSET: f32 = 10.0;
/// Where the tick of what is on goes.
const TICK: f32 = 22.0;
const NARROWEST: f32 = 200.0;
const WIDEST: f32 = 380.0;
/// The tallest a menu gets before it scrolls.
const TALLEST: f32 = 560.0;

#[derive(Debug, Clone)]
pub enum Entry {
    Item(Item),
    Submenu {
        label: String,
        entries: Vec<Entry>,
    },
    /// A line between two groups.
    Rule,
}

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub label: String,
    /// The keys that do the same, as they are read: `Ctrl+T`.
    pub shortcut: String,
    pub enabled: bool,
    /// For what is turned on and off: whether it is on.
    pub checked: Option<bool>,
    /// What the browser knows it by.
    pub key: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Choose(usize),
    /// A submenu was entered or left: the menu has another size.
    Resized,
    Close,
}

/// A row of the page being shown.
#[derive(Clone, Copy)]
enum Row<'a> {
    Back(&'a str),
    Entry(usize, &'a Entry),
}

impl Row<'_> {
    fn usable(self) -> bool {
        match self {
            Row::Back(_) | Row::Entry(_, Entry::Submenu { .. }) => true,
            Row::Entry(_, Entry::Item(item)) => item.enabled,
            Row::Entry(_, Entry::Rule) => false,
        }
    }

    fn height(self) -> f32 {
        match self {
            Row::Entry(_, Entry::Rule) => RULE,
            _ => ROW,
        }
    }
}

/// What pressing a row asks for.
#[derive(Clone, Copy)]
enum Pressed {
    Choose(usize),
    Enter(usize),
    Back,
}

pub struct Menu {
    entries: Vec<Entry>,
    /// The submenus gone into, each by its place in the one before.
    open: Vec<usize>,
    /// The row the keyboard or the pointer is on.
    active: Option<usize>,
    /// The keyboard moved it: it takes the focus and is brought into view.
    moved: bool,
}

/// About how wide the longest of a page's rows is, without the margins.
fn widest(entries: &[Entry]) -> f32 {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Item(item) => {
                let shortcut = match item.shortcut.chars().count() {
                    0 => 0.0,
                    n => 24.0 + n as f32 * 6.2,
                };
                let tick = if item.checked.is_some() { TICK } else { 0.0 };
                item.label.chars().count() as f32 * 6.5 + shortcut + tick
            }
            Entry::Submenu { label, .. } => label.chars().count() as f32 * 6.5 + 24.0,
            Entry::Rule => 0.0,
        })
        .fold(0.0, f32::max)
}

impl Menu {
    pub fn new(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            open: Vec::new(),
            active: None,
            moved: false,
        }
    }

    /// The label of the submenu shown, and its entries; `None` for the menu itself.
    fn page(&self) -> (Option<&str>, &[Entry]) {
        let mut title = None;
        let mut entries = self.entries.as_slice();
        for &at in &self.open {
            let Some(Entry::Submenu {
                label,
                entries: in_it,
            }) = entries.get(at)
            else {
                break;
            };
            title = Some(label.as_str());
            entries = in_it;
        }
        (title, entries)
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let (title, entries) = self.page();
        title
            .map(Row::Back)
            .into_iter()
            .chain(entries.iter().enumerate().map(|(i, e)| Row::Entry(i, e)))
            .collect()
    }

    /// The size of the page being shown.
    pub fn size(&self) -> Vec2 {
        let (title, entries) = self.page();
        let back = title.map_or(0.0, |t| t.chars().count() as f32 * 6.5 + TICK);
        let width = (widest(entries).max(back) + 2.0 * (PAD + INSET)).clamp(NARROWEST, WIDEST);
        let rows: f32 = self.rows().into_iter().map(Row::height).sum();
        vec2(width.ceil(), (rows + 2.0 * PAD).min(TALLEST))
    }

    /// The next row that can be used from `from`, going down or up and around the ends.
    fn step(&self, from: Option<usize>, down: bool) -> Option<usize> {
        let rows = self.rows();
        let count = rows.len();
        let start = match (from, down) {
            (Some(at), true) => at + 1,
            (Some(at), false) => at + count - 1,
            (None, true) => 0,
            (None, false) => count.saturating_sub(1),
        };
        (0..count)
            .map(|i| {
                let way = if down { i } else { count - i };
                (start + way) % count
            })
            .find(|&at| rows[at].usable())
    }

    fn pressed(row: Row<'_>) -> Option<Pressed> {
        match row {
            Row::Back(_) => Some(Pressed::Back),
            Row::Entry(at, Entry::Submenu { .. }) => Some(Pressed::Enter(at)),
            Row::Entry(_, Entry::Item(item)) if item.enabled => Some(Pressed::Choose(item.key)),
            Row::Entry(..) => None,
        }
    }

    fn act(&mut self, pressed: Pressed, keys: bool) -> Outcome {
        match pressed {
            Pressed::Choose(key) => return Outcome::Choose(key),
            Pressed::Enter(at) => {
                self.open.push(at);
                self.active = None;
                // With the keyboard, on the first thing in there rather than the way back.
                if keys {
                    self.active = self.step(Some(0), true);
                }
            }
            Pressed::Back => {
                let left = self.open.pop();
                // With the keyboard, back on the submenu that was left.
                let header = usize::from(!self.open.is_empty());
                self.active = left.filter(|_| keys).map(|at| at + header);
            }
        }
        self.moved = keys;
        Outcome::Resized
    }

    /// What the keys pressed since the last frame ask for, one after another: several can come
    /// in one frame.
    fn keys(&mut self, ui: &Ui) -> Option<Outcome> {
        let pressed: Vec<(Key, bool)> = ui.input_mut(|i| {
            let mut ours = Vec::new();
            i.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let plain = !(modifiers.ctrl || modifiers.alt || modifiers.command);
                let of_a_menu = matches!(
                    key,
                    Key::ArrowDown
                        | Key::ArrowUp
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::Home
                        | Key::End
                        | Key::Enter
                        | Key::Space
                        | Key::Escape
                        | Key::Tab
                );
                if plain && of_a_menu {
                    ours.push((*key, modifiers.shift));
                }
                !(plain && of_a_menu)
            });
            ours
        });
        for (key, shift) in pressed {
            if let Some(outcome) = self.key(key, shift) {
                // What follows was meant for what comes of this.
                return Some(outcome);
            }
        }
        None
    }

    fn key(&mut self, key: Key, shift: bool) -> Option<Outcome> {
        let to = match key {
            Key::ArrowDown => self.step(self.active, true),
            Key::ArrowUp => self.step(self.active, false),
            Key::Tab => self.step(self.active, !shift),
            Key::Home => self.step(None, true),
            Key::End => self.step(None, false),
            Key::Escape if self.open.is_empty() => return Some(Outcome::Close),
            Key::Escape => return Some(self.act(Pressed::Back, true)),
            Key::ArrowLeft if !self.open.is_empty() => return Some(self.act(Pressed::Back, true)),
            Key::ArrowRight | Key::Enter | Key::Space => {
                let pressed = self
                    .active
                    .and_then(|at| self.rows().get(at).copied().and_then(Self::pressed))
                    .filter(|p| key != Key::ArrowRight || matches!(p, Pressed::Enter(_)));
                return pressed.map(|p| self.act(p, true));
            }
            _ => None,
        };
        if to.is_some() {
            self.active = to;
            self.moved = true;
        }
        None
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        if let Some(outcome) = self.keys(ui) {
            ui.ctx().request_repaint();
            return Some(outcome);
        }
        // Only a pointer that moves takes the highlight from the keyboard.
        let moving = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::PointerMoved(_))));
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let depth = self.open.len();
        let ticks = self
            .page()
            .1
            .iter()
            .any(|e| matches!(e, Entry::Item(item) if item.checked.is_some()));
        let (mut over, mut pressed) = (None, None);
        let (active, moved) = (self.active, self.moved);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(PAD)));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt(("brujula-menu", depth))
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                for (at, row) in self.rows().into_iter().enumerate() {
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row.height()),
                        Sense::hover(),
                    );
                    let place = Place {
                        id: Id::unique(("brujula-menu", depth, at)),
                        rect,
                        active: active == Some(at),
                        ticks,
                    };
                    let Some(response) = entry(ui, look, place, row) else {
                        continue;
                    };
                    if moving && response.hovered() && row.usable() {
                        over = Some(at);
                    }
                    if response.clicked() {
                        pressed = Self::pressed(row);
                    }
                    if moved && active == Some(at) {
                        response.request_focus();
                        response.scroll_to_me(None::<Align>);
                    }
                }
            });
        self.moved = false;
        if over.is_some() {
            self.active = over;
        }
        let outcome = pressed.map(|p| self.act(p, false));
        if outcome.is_some() || over != active {
            ui.ctx().request_repaint();
        }
        outcome
    }
}

struct Place {
    id: Id,
    rect: Rect,
    active: bool,
    /// Room is left for ticks on every row of the page.
    ticks: bool,
}

/// One row; `None` for a line between groups.
fn entry(ui: &mut Ui, look: &Look, place: Place, row: Row<'_>) -> Option<egui::Response> {
    let rect = place.rect;
    if let Row::Entry(_, Entry::Rule) = row {
        ui.painter().hline(
            rect.x_range().shrink(4.0),
            rect.center().y,
            Stroke::new(1.0, look.line),
        );
        return None;
    }
    let usable = row.usable();
    let sense = if usable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, place.id, sense);
    // The keys are the menu's: egui must not move the focus with them on its own.
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            place.id,
            EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
    if place.active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), look.hover);
    }
    let middle = rect.center().y;
    let ink = if usable { look.ink } else { look.faint };
    let mut left = rect.left() + INSET;
    let mut right = rect.right() - INSET;
    let square = |x: f32| Rect::from_center_size(pos2(x, middle), vec2(14.0, 14.0));
    let (label, font) = match row {
        Row::Back(title) => {
            icon(ui, square(left + 7.0), "chevron-left", look.quiet);
            left += TICK;
            (title, look.strong(13.0))
        }
        Row::Entry(_, Entry::Submenu { label, .. }) => {
            icon(ui, square(right - 7.0), "chevron-right", look.quiet);
            right -= TICK;
            if place.ticks {
                left += TICK;
            }
            (label.as_str(), look.regular(13.0))
        }
        Row::Entry(_, Entry::Item(item)) => {
            if item.checked == Some(true) {
                icon(ui, square(left + 7.0), "check", look.accent);
            }
            if place.ticks {
                left += TICK;
            }
            if !item.shortcut.is_empty() {
                let drawn = ui.painter().text(
                    pos2(right, middle),
                    Align2::RIGHT_CENTER,
                    &item.shortcut,
                    look.regular(12.0),
                    look.faint,
                );
                right = drawn.left() - 12.0;
            }
            (item.label.as_str(), look.regular(13.0))
        }
        Row::Entry(_, Entry::Rule) => return None,
    };
    line(
        ui,
        pos2(left, middle),
        (right - left).max(0.0),
        label,
        font,
        ink,
    );
    let name = match row {
        Row::Back(title) => format!("Volver, {title}"),
        Row::Entry(_, Entry::Submenu { .. }) => format!("{label}, submenú"),
        Row::Entry(_, Entry::Item(item)) if !item.shortcut.is_empty() => {
            format!("{label}, {}", item.shortcut)
        }
        Row::Entry(..) => label.to_owned(),
    };
    response.widget_info(|| match row {
        Row::Entry(_, Entry::Item(item)) if item.checked.is_some() => {
            WidgetInfo::selected(Role::CheckBox, usable, item.checked == Some(true), &name)
        }
        _ => WidgetInfo::labeled(Role::Button, usable, &name),
    });
    Some(response)
}

#[cfg(test)]
mod tests;

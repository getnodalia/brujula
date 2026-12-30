// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of a `<select>` of a page.

use brujula_core::suggest::fold;
use egui::style::ScrollAnimation;
use egui::{
    pos2, vec2, Align, CornerRadius, Event, EventFilter, Id, Key, Rect, Role, ScrollArea, Sense,
    Ui, Vec2, WidgetInfo,
};

use crate::look::Look;
use crate::sidebar::{icon, line};
use crate::tabbar::Tip;

const ROW: f32 = 30.0;
/// Around the rows.
const PAD: f32 = 6.0;
const INSET: f32 = 10.0;
/// Where the tick of what is chosen goes.
const TICK: f32 = 22.0;
/// How far in the options of a group are.
const IN_GROUP: f32 = 12.0;
/// About how wide a letter is, to give the list a width before it is on screen.
const LETTER: f32 = 6.8;
const NARROWEST: f32 = 160.0;
const WIDEST: f32 = 440.0;
/// As wide as a list gets, however wide its field.
const AS_WIDE_AS_EVER: f32 = 640.0;
/// The tallest the rows get before they scroll.
const TALLEST: f32 = 390.0;
/// The rows PageUp and PageDown go over.
const LEAF: usize = 10;
/// How long after a letter the next one is part of the same word, in seconds.
const TYPING: f64 = 1.0;

/// One row of the list, as the page has it.
#[derive(Debug, Clone, Default)]
pub struct Choice {
    pub label: String,
    /// What the page says about it, shown beside the pointer.
    pub hint: String,
    pub enabled: bool,
    /// The name of a group, not something to choose.
    pub group: bool,
    /// It belongs to the group above.
    pub in_group: bool,
    pub selected: bool,
}

impl Choice {
    fn usable(&self) -> bool {
        self.enabled && !self.group
    }

    fn indent(&self) -> f32 {
        if self.group {
            0.0
        } else if self.in_group {
            TICK + IN_GROUP
        } else {
            TICK
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The row at this place.
    Choose(usize),
    Close,
}

pub struct Picklist {
    choices: Vec<Choice>,
    narrowest: f32,
    /// The row the keyboard or the pointer is on.
    active: Option<usize>,
    /// The keyboard moved it: it takes the focus and is brought into view.
    moved: bool,
    /// It has not been on screen yet.
    opening: bool,
    /// The letters of the word being typed, and when the last one came.
    typed: String,
    typed_at: f64,
}

impl Picklist {
    /// `narrowest` is the width of the field on the page.
    pub fn new(choices: Vec<Choice>, narrowest: f32) -> Self {
        let active = choices
            .iter()
            .position(|c| c.selected && c.usable())
            .or_else(|| choices.iter().position(Choice::usable));
        Self {
            choices,
            narrowest,
            active,
            moved: true,
            opening: true,
            typed: String::new(),
            typed_at: 0.0,
        }
    }

    pub fn size(&self) -> Vec2 {
        let longest = self
            .choices
            .iter()
            .map(|c| c.label.chars().count() as f32 * LETTER + c.indent())
            .fold(0.0, f32::max);
        let width = (longest + 2.0 * (PAD + INSET))
            .min(WIDEST)
            .max(self.narrowest.min(AS_WIDE_AS_EVER))
            .max(NARROWEST);
        let rows = self.choices.len().max(1) as f32 * ROW;
        vec2(width.ceil(), rows.min(TALLEST) + 2.0 * PAD)
    }

    /// The row the keyboard or the pointer is on.
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    /// The first row that can be chosen among those given, in their order.
    fn first(&self, mut places: impl Iterator<Item = usize>) -> Option<usize> {
        places.find(|&at| self.choices.get(at).is_some_and(Choice::usable))
    }

    /// `by` rows further down, or up, stopping at the ends.
    fn step(&self, by: usize, down: bool) -> Option<usize> {
        let mut at = self.active?;
        for _ in 0..by {
            let next = if down {
                self.first(at + 1..self.choices.len())
            } else {
                self.first((0..at).rev())
            };
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        Some(at)
    }

    /// The option whose name starts as what has been typed. One letter over and over goes
    /// through those that start with it.
    fn seek(&self) -> Option<usize> {
        let mut letters = self.typed.chars();
        let first = letters.next()?;
        let cycling = letters.all(|c| c == first);
        let wanted = if cycling {
            first.to_string()
        } else {
            self.typed.clone()
        };
        let from = self.active.map_or(0, |at| at + usize::from(cycling));
        let count = self.choices.len();
        self.first(
            (0..count)
                .map(|i| (from + i) % count)
                .filter(|&at| folded(&self.choices[at].label).starts_with(&wanted)),
        )
    }

    fn keys(&mut self, ui: &Ui) -> Option<Outcome> {
        let now = ui.input(|i| i.time);
        let events: Vec<Event> = ui.input_mut(|i| {
            let mut ours = Vec::new();
            i.events.retain(|event| {
                let taken = match event {
                    Event::Text(_) => true,
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        !(modifiers.ctrl || modifiers.alt || modifiers.command)
                            && matches!(
                                key,
                                Key::ArrowDown
                                    | Key::ArrowUp
                                    | Key::ArrowLeft
                                    | Key::ArrowRight
                                    | Key::Home
                                    | Key::End
                                    | Key::PageUp
                                    | Key::PageDown
                                    | Key::Enter
                                    | Key::Space
                                    | Key::Escape
                                    | Key::Tab
                            )
                    }
                    _ => false,
                };
                if taken {
                    ours.push(event.clone());
                }
                !taken
            });
            ours
        });
        for event in events {
            let typing = !self.typed.is_empty() && now - self.typed_at < TYPING;
            let to = match event {
                Event::Text(text) => {
                    // A space on its own chooses; inside a word it is part of it.
                    if !typing {
                        self.typed.clear();
                        if text.trim().is_empty() {
                            continue;
                        }
                    }
                    self.typed.push_str(&folded(&text));
                    self.typed_at = now;
                    self.seek()
                }
                Event::Key { key, .. } => match key {
                    Key::ArrowDown | Key::ArrowRight => self.step(1, true),
                    Key::ArrowUp | Key::ArrowLeft => self.step(1, false),
                    Key::PageDown => self.step(LEAF, true),
                    Key::PageUp => self.step(LEAF, false),
                    Key::Home => self.first(0..self.choices.len()),
                    Key::End => self.first((0..self.choices.len()).rev()),
                    Key::Space if typing => continue,
                    Key::Enter | Key::Space => match self.active {
                        Some(at) => return Some(Outcome::Choose(at)),
                        None => continue,
                    },
                    Key::Escape | Key::Tab => return Some(Outcome::Close),
                    _ => continue,
                },
                _ => continue,
            };
            if to.is_some() {
                self.active = to;
                self.moved = true;
            }
        }
        None
    }

    /// Draws over the whole of `ui` and says what the person did.
    pub fn ui(&mut self, ui: &mut Ui, look: &Look, tip: &mut Option<Tip>) -> Option<Outcome> {
        if let Some(outcome) = self.keys(ui) {
            return Some(outcome);
        }
        // Only a pointer that moves takes the highlight from the keyboard.
        let moving = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::PointerMoved(_))));
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let (active, moved, opening) = (self.active, self.moved, self.opening);
        let (mut over, mut pressed, mut said) = (None, None, None);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink(PAD)));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        let count = self.choices.len();
        // Only the rows in sight are drawn: a page can list thousands.
        ScrollArea::vertical()
            .id_salt("brujula-picklist")
            .auto_shrink([false, false])
            .show_viewport(&mut child, |ui, seen| {
                ui.set_height(count as f32 * ROW);
                let whole = ui.max_rect();
                let row = |at: usize| {
                    Rect::from_min_size(
                        pos2(whole.left(), whole.top() + at as f32 * ROW),
                        vec2(whole.width(), ROW),
                    )
                };
                if let Some(at) = active.filter(|_| moved) {
                    // What is chosen is in the middle when the list opens.
                    let place = opening.then_some(Align::Center);
                    ui.scroll_to_rect_animation(row(at), place, ScrollAnimation::none());
                    ui.ctx().request_repaint();
                }
                let from = (seen.min.y / ROW).floor().max(0.0) as usize;
                let to = ((seen.max.y / ROW).ceil().max(0.0) as usize).min(count);
                for (at, choice) in self.choices.iter().enumerate().take(to).skip(from) {
                    let response = entry(ui, look, row(at), at, choice, active == Some(at));
                    if response.hovered() {
                        said =
                            Tip::over(&response, &choice.hint).filter(|tip| !tip.text.is_empty());
                        if moving && choice.usable() {
                            over = Some(at);
                        }
                    }
                    if response.clicked() && choice.usable() {
                        pressed = Some(Outcome::Choose(at));
                    }
                    if moved && active == Some(at) {
                        response.request_focus();
                    }
                }
            });
        *tip = said;
        self.moved = false;
        self.opening = false;
        if over.is_some() {
            self.active = over;
            if over != active {
                ui.ctx().request_repaint();
            }
        }
        pressed
    }
}

fn folded(text: &str) -> String {
    fold(&text.trim_start().to_lowercase())
}

/// One row of the list.
fn entry(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    at: usize,
    choice: &Choice,
    active: bool,
) -> egui::Response {
    let id = Id::unique(("brujula-picklist", at));
    let sense = if choice.usable() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    // The keys are the list's: egui must not move the focus with them on its own.
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), look.hover);
    }
    let middle = rect.center().y;
    let left = rect.left() + INSET + choice.indent();
    let width = (rect.right() - INSET - left).max(0.0);
    let (font, ink) = if choice.group {
        (look.strong(11.5), look.quiet)
    } else if choice.usable() {
        (look.regular(13.0), look.ink)
    } else {
        (look.regular(13.0), look.faint)
    };
    if choice.selected {
        let tick = pos2(left - TICK + 7.0, middle);
        icon(
            ui,
            Rect::from_center_size(tick, vec2(14.0, 14.0)),
            "check",
            look.accent,
        );
    }
    line(ui, pos2(left, middle), width, &choice.label, font, ink);
    let said = choice.label.as_str();
    response.widget_info(|| {
        if choice.group {
            WidgetInfo::labeled(Role::Label, true, said)
        } else {
            WidgetInfo::selected(Role::ListBoxOption, choice.enabled, choice.selected, said)
        }
    });
    response
}

#[cfg(test)]
mod tests;

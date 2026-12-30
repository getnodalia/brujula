// SPDX-License-Identifier: GPL-3.0-or-later
//! What the text fields share: the menu of the right button and how they are first focused.

use egui::{
    text::{CCursor, CCursorRange},
    vec2, Align2, CornerRadius, Frame, Id, Key, Modifiers, PointerButton, Popup, Rect, Response,
    RichText, Role, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo,
};

use crate::look::Look;

/// An editing command of a field. The browser hands it to the view as GTK would, and the
/// field that has the keyboard carries it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Adds the field `id` with `add` so that opening its menu keeps what is selected. egui puts
/// the cursor where any button goes down, which would leave nothing to cut or copy.
pub(crate) fn keeping_selection<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let selected = ui
        .input(|i| i.pointer.button_pressed(PointerButton::Secondary))
        .then(|| TextEdit::load_state(ui.ctx(), id))
        .flatten()
        .and_then(|state| state.cursor.char_range())
        .filter(|range| !range.is_empty());
    let added = add(ui);
    if let (Some(range), Some(mut state)) = (selected, TextEdit::load_state(ui.ctx(), id)) {
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), id);
    }
    added
}

/// Whether Escape was pressed for the view itself: with a menu open over one of its fields,
/// it is the menu that it closes.
pub(crate) fn escape(ui: &mut Ui) -> bool {
    !Popup::is_any_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// Gives the keyboard to the field `id` with its whole `text` selected, so that typing
/// replaces it.
pub(crate) fn focus_all(ui: &Ui, field: &Response, id: Id, text: &str) {
    field.request_focus();
    let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(text.chars().count()),
    )));
    state.store(ui.ctx(), id);
    ui.ctx().request_repaint();
}

/// What the menu of a field offers.
pub const EDITS: [(Edit, &str); 4] = [
    (Edit::Cut, "Cortar"),
    (Edit::Copy, "Copiar"),
    (Edit::Paste, "Pegar"),
    (Edit::SelectAll, "Seleccionar todo"),
];

/// Cut, copy, paste and select all on `field`. Says which was chosen.
pub(crate) fn menu(field: &Response) -> Option<Edit> {
    menu_of(field, 0)
}

/// The menu without the first `left_out` of its commands.
pub(crate) fn menu_of(field: &Response, left_out: usize) -> Option<Edit> {
    let mut chosen = None;
    // Escape on the menu takes egui's keyboard focus with it: the field has it back.
    let escaped = field.context_menu_opened() && field.ctx.input(|i| i.key_pressed(Key::Escape));
    field.context_menu(|ui: &mut Ui| {
        for (edit, name) in EDITS.into_iter().skip(left_out) {
            if ui.button(name).clicked() {
                chosen = Some(edit);
                ui.close();
            }
        }
    });
    // The command goes to whatever has the keyboard.
    if chosen.is_some() || escaped {
        field.request_focus();
    }
    chosen
}

/// One line of text in a well of its own, outlined while it has the keyboard. It is read aloud
/// as `name`, which is also what it shows while empty unless `hint` says otherwise.
pub(crate) struct Boxed<'a> {
    pub id: Id,
    pub name: &'a str,
    pub hint: &'a str,
    pub limit: usize,
}

impl Boxed<'_> {
    pub(crate) fn show(self, ui: &mut Ui, look: &Look, at: Rect, text: &mut String) -> Response {
        self.show_as(ui, look, at, text, false, 0.0)
    }

    /// The same field, with what is in it `hidden` as a password is, and `tail` points at its
    /// end left free for a button inside it.
    pub(crate) fn show_as(
        self,
        ui: &mut Ui,
        look: &Look,
        at: Rect,
        text: &mut String,
        hidden: bool,
        tail: f32,
    ) -> Response {
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(at, radius, look.sunken);
        let mut inner = at.shrink2(vec2(10.0, 0.0));
        inner.max.x -= tail;
        let edit = TextEdit::singleline(text)
            .password(hidden)
            .id(self.id)
            .frame(Frame::NONE)
            .font(look.regular(13.5))
            .text_color(look.ink)
            .hint_text(
                RichText::new(self.hint)
                    .font(look.regular(13.5))
                    .color(look.faint),
            )
            .char_limit(self.limit)
            .desired_width(inner.width())
            .align(Align2::LEFT_CENTER)
            .min_size(inner.size());
        let response = keeping_selection(ui, self.id, |ui| ui.put(inner, edit));
        // What names it must not call a hidden field a plain one.
        let role = if hidden {
            Role::PasswordInput
        } else {
            Role::TextInput
        };
        response.widget_info(|| WidgetInfo::labeled(role, true, self.name));
        if response.has_focus() {
            ui.painter().rect_stroke(
                at,
                radius,
                Stroke::new(1.5, look.accent),
                StrokeKind::Inside,
            );
        }
        response
    }
}

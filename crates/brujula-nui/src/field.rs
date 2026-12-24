// SPDX-License-Identifier: GPL-3.0-or-later
//! What the text fields share: the menu of the right button.

use egui::{Id, PointerButton, Response, TextEdit, Ui};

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

/// Cut, copy, paste and select all on `field`. Says which was chosen.
pub(crate) fn menu(field: &Response) -> Option<Edit> {
    let mut chosen = None;
    field.context_menu(|ui: &mut Ui| {
        for (edit, name) in [
            (Edit::Cut, "Cortar"),
            (Edit::Copy, "Copiar"),
            (Edit::Paste, "Pegar"),
            (Edit::SelectAll, "Seleccionar todo"),
        ] {
            if ui.button(name).clicked() {
                chosen = Some(edit);
                ui.close();
            }
        }
    });
    // The command goes to whatever has the keyboard.
    if chosen.is_some() {
        field.request_focus();
    }
    chosen
}

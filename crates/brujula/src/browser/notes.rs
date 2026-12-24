//! The notepad of each space, in a popover from the sidebar.

use super::*;

use brujula_core::notes::Notes;
use brujula_nui::notes as view;

use crate::popup::Popup;

pub(super) fn load() -> Notes {
    std::fs::read_to_string(paths::notes_file())
        .map(|t| Notes::from_json(&t))
        .unwrap_or_default()
}

impl Browser {
    pub(super) fn show_notes(self: &Rc<Self>, button: egui::Rect) {
        let (space, name) = {
            let spaces = self.spaces.borrow();
            let id = spaces.current();
            (
                id,
                spaces.get(id).map(|s| s.name.clone()).unwrap_or_default(),
            )
        };
        // The text of a drawn field reaches a screen reader as one block, with no way to move
        // through it: with a reader on, the notes are GTK's.
        let pop = if crate::a11y::screen_reader() {
            self.notes_gtk(space, &name)
        } else {
            self.notes_drawn(space, &name)
        };
        let this = Rc::downgrade(self);
        pop.connect_closed(move |_| {
            if let Some(b) = this.upgrade() {
                b.save_notes();
            }
        });
        side::open_under(self.side_list.widget(), &pop, button);
    }

    /// The notepad of `space`, drawn by Nodalia UI.
    fn notes_drawn(self: &Rc<Self>, space: u32, name: &str) -> gtk::Popover {
        let pop = gtk::Popover::new();
        let notes = RefCell::new(view::Notes::new(self.notes.borrow().get(space)));
        let title = format!("Notas · {name}");
        let this = Rc::downgrade(self);
        let close = pop.downgrade();
        let popup = Popup::new(
            self.side_list.look(),
            move |ui, look| notes.borrow_mut().ui(ui, look, &title),
            move |outcome, surface| match outcome {
                view::Outcome::Changed(text) => {
                    if let Some(b) = this.upgrade() {
                        b.write_notes(space, &text);
                    }
                }
                view::Outcome::Edit(edit) => surface.edit(edit),
                view::Outcome::Close => {
                    if let Some(pop) = close.upgrade() {
                        pop.popdown();
                    }
                }
            },
        );
        popup.set_size(view::SIZE);
        pop.set_child(Some(&popup.surface.root));
        pop.connect_map(move |_| popup.show());
        pop
    }

    fn write_notes(self: &Rc<Self>, space: u32, content: &str) {
        if self.notes.borrow_mut().set(space, content) {
            self.schedule_notes_save();
        }
    }

    /// The notepad of `space` in GTK's own text view.
    fn notes_gtk(self: &Rc<Self>, space: u32, name: &str) -> gtk::Popover {
        let pop = gtk::Popover::new();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
        col.set_margin_top(8);
        col.set_margin_bottom(8);
        col.set_margin_start(8);
        col.set_margin_end(8);
        let title = gtk::Label::new(Some(&format!("Notas · {name}")));
        title.set_xalign(0.0);
        title.add_css_class("heading");
        let text = gtk::TextView::new();
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        text.set_left_margin(6);
        text.set_right_margin(6);
        text.set_top_margin(6);
        text.set_bottom_margin(6);
        text.buffer().set_text(self.notes.borrow().get(space));
        let scroller = gtk::ScrolledWindow::builder()
            .child(&text)
            .min_content_width(300)
            .min_content_height(280)
            .build();
        scroller.add_css_class("brujula-notes");
        col.append(&title);
        col.append(&scroller);
        pop.set_child(Some(&col));
        let this = Rc::downgrade(self);
        text.buffer().connect_changed(move |buffer| {
            let Some(b) = this.upgrade() else { return };
            let (start, end) = buffer.bounds();
            let content = buffer.text(&start, &end, false).to_string();
            b.write_notes(space, &content);
        });
        pop.connect_map(move |_| {
            text.grab_focus();
        });
        pop
    }

    pub(super) fn save_notes(&self) {
        if self.private {
            return;
        }
        let _ = paths::write_atomic(&paths::notes_file(), &self.notes.borrow().to_json());
    }

    /// Writes the notes soon, once, while the user is typing.
    fn schedule_notes_save(self: &Rc<Self>) {
        if self.notes_save_queued.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
            if let Some(b) = this.upgrade() {
                b.notes_save_queued.set(false);
                b.save_notes();
            }
        });
    }
}

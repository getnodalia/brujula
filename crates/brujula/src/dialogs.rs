// SPDX-License-Identifier: GPL-3.0-or-later
//! Questions and notices, drawn with Nodalia UI on the dialog layer of the window, which dims
//! what is behind them and takes Escape and clicks outside.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use brujula_nui::dialog::{Button, Dialog, Kind, Outcome};
use brujula_nui::look::Look;
use brujula_passkeys::QrMatrix;
use nodalia_gtk as ndl;
use nodalia_gtk::gtk::{self, gdk, glib, prelude::*};

use crate::a11y;
use crate::popup::Popup;

/// The shortest the view gets in a window too small for it.
const SHORTEST: i32 = 96;

thread_local! {
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

/// The look the dialogs opened from now on are drawn with.
pub fn set_look(look: Look) {
    LOOK.set(Some(look));
}

fn look() -> Look {
    LOOK.with_borrow(Clone::clone).unwrap_or_else(|| {
        let still = gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations());
        Look::new(ndl::StyleManager::default().is_dark(), "", still)
    })
}

/// A dialog that is on screen.
pub struct Open {
    dialog: ndl::Dialog,
    view: Rc<RefCell<Dialog>>,
}

impl Open {
    /// Takes it away without an answer.
    pub fn close(&self) {
        self.dialog.force_close();
    }

    pub fn is_open(&self) -> bool {
        self.dialog.parent().is_some()
    }

    /// Changes the line under its code.
    pub fn set_note(&self, note: &str) {
        self.view.borrow_mut().set_note(note);
        self.redraw();
    }

    /// Changes the code that changes with time.
    pub fn set_timed(&self, code: &str, left: f32, note: &str) {
        self.view.borrow_mut().set_timed(code, left, note);
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(view) = self.dialog.child() {
            redraw(&view);
        }
    }
}

/// What becomes of a dialog once one of its buttons is chosen.
pub enum Reply {
    /// It goes, and then this is done.
    Close(Box<dyn FnOnce()>),
    Stay,
    /// It stays and says `why`; `clear` empties what was typed.
    Refuse {
        why: String,
        clear: bool,
    },
}

/// Asks for a new frame of the area inside `widget`.
fn redraw(widget: &gtk::Widget) {
    if let Some(area) = widget.first_child().and_downcast::<gtk::GLArea>() {
        area.queue_render();
    }
}

fn keyboard() -> Option<gdk::Device> {
    gdk::Display::default()?.default_seat()?.keyboard()
}

/// Puts `view` over `parent`'s window. `done` gets the place of the button chosen and what was
/// written in the field; Escape and a click outside choose the one that cancels.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    view: Dialog,
    done: impl FnOnce(usize, String) + 'static,
) -> Open {
    let done = Cell::new(Some(done));
    present_with(parent, view, move |place, view| {
        // One answer only, however many ways it came.
        let Some(done) = done.take() else {
            return Reply::Stay;
        };
        let text = view.text().to_owned();
        Reply::Close(Box::new(move || done(place, text)))
    })
}

/// The same, where `handle` says of each button chosen whether the dialog goes or stays.
pub fn present_with(
    parent: &impl IsA<gtk::Widget>,
    mut view: Dialog,
    handle: impl Fn(usize, &Dialog) -> Reply + 'static,
) -> Open {
    let parent = parent.as_ref();
    let look = look();
    let width = view.width().ceil() as i32;
    let height = view.measure(&look).ceil() as i32;
    let cancel = view.cancel();

    let dialog = ndl::Dialog::new();
    dialog.set_title(view.heading());
    dialog.update_property(&[
        gtk::accessible::Property::Label(view.heading()),
        gtk::accessible::Property::Description(view.body()),
    ]);
    dialog.set_content_width(width);
    dialog.set_content_height(height);
    dialog.set_can_close(false);

    let view = Rc::new(RefCell::new(view));
    // Why the last answer was not taken, for the screen reader to hear.
    let refused: Rc<RefCell<Option<String>>> = Rc::default();
    let answer: Rc<dyn Fn(usize)> = {
        let (dialog, view, refused) = (dialog.downgrade(), view.clone(), refused.clone());
        Rc::new(move |place| {
            let reply = handle(place, &view.borrow());
            match reply {
                Reply::Close(then) => {
                    if let Some(dialog) = dialog.upgrade() {
                        dialog.force_close();
                    }
                    then();
                }
                Reply::Stay => view.borrow_mut().again(),
                Reply::Refuse { why, clear } => {
                    view.borrow_mut().refuse(&why, clear);
                    refused.replace(Some(why));
                }
            }
        })
    };

    let drawn = view.clone();
    let (chosen, sized) = (answer.clone(), dialog.downgrade());
    let popup = Popup::new(
        look,
        move |ui, look| {
            let mut view = drawn.borrow_mut();
            view.set_caps_lock(keyboard().is_some_and(|k| k.is_caps_locked()));
            view.ui(ui, look)
        },
        move |outcome, surface| match outcome {
            Outcome::Answer(place) => {
                chosen(place);
                if let Some(why) = refused.take().filter(|_| a11y::screen_reader()) {
                    surface
                        .area
                        .announce(&why, gtk::AccessibleAnnouncementPriority::High);
                }
            }
            Outcome::Edit(edit) => surface.edit(edit),
            Outcome::Height(height) => {
                if let Some(dialog) = sized.upgrade() {
                    dialog.set_content_height(height.ceil() as i32);
                }
            }
        },
    );
    popup
        .surface
        .root
        .set_size_request(width, height.min(SHORTEST));
    dialog.set_child(Some(&popup.surface.root));
    dialog.connect_close_attempt(move |_| answer(cancel));

    // Caps lock changes what the field warns of, and no key press says so.
    let caps = keyboard().map(|keyboard| {
        let area = popup.surface.area.downgrade();
        let id = keyboard.connect_caps_lock_state_notify(move |_| {
            if let Some(area) = area.upgrade() {
                area.queue_render();
            }
        });
        (keyboard, id)
    });
    // Where the keyboard was, to give it back.
    let before = parent
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
    let held = RefCell::new(Some((popup.clone(), caps)));
    dialog.connect_closed(move |_| {
        let Some((popup, caps)) = held.take() else {
            return;
        };
        if let Some((keyboard, id)) = caps {
            keyboard.disconnect(id);
        }
        if let Some(back) = before.as_ref().filter(|w| w.is_mapped()) {
            back.grab_focus();
        }
        drop(popup);
        glib::idle_add_local_once(crate::memory::give_back);
    });

    dialog.present(Some(parent));
    popup.show();
    Open { dialog, view }
}

/// A message with one button.
pub fn notice(parent: &impl IsA<gtk::Widget>, heading: &str, body: &str) {
    let ok = vec![Button::new("Entendido", Kind::Plain)];
    present(parent, Dialog::new(heading, body, ok, 0, 0), |_, _| {});
}

/// `view` with the code of `matrix` in it, and `note` under it.
pub fn with_code(view: Dialog, matrix: &QrMatrix, note: &str) -> Dialog {
    let size = matrix.size();
    let dark = (0..size * size)
        .map(|at| matrix.is_dark(at % size, at / size))
        .collect();
    view.with_code(size, dark, note)
}

/// A page asked to save a program or a script. Nothing is saved until the person says so;
/// `done` gets whether they did.
pub fn ask_program_download(
    parent: &impl IsA<gtk::Widget>,
    name: &str,
    done: impl Fn(bool) + 'static,
) {
    ask(
        parent,
        "¿Descargar este archivo?",
        &format!(
            "«{name}» es un programa o un script. Se guarda en Descargas sin permiso de \
             ejecución y no se abre solo: dáselo tú solo si te fías de quien lo ofrece."
        ),
        &[
            Choice::plain("no", "Cancelar"),
            Choice::suggested("yes", "Descargar"),
        ],
        "no",
        "no",
        move |id| done(id == "yes"),
    );
}

/// One answer of a question: its id, its label and how it looks.
pub struct Choice {
    pub id: &'static str,
    pub label: &'static str,
    pub look: Kind,
}

impl Choice {
    pub const fn plain(id: &'static str, label: &'static str) -> Self {
        Self {
            id,
            label,
            look: Kind::Plain,
        }
    }

    pub const fn suggested(id: &'static str, label: &'static str) -> Self {
        Self {
            id,
            label,
            look: Kind::Suggested,
        }
    }

    pub const fn destructive(id: &'static str, label: &'static str) -> Self {
        Self {
            id,
            label,
            look: Kind::Destructive,
        }
    }
}

/// A question with answers; `cancel` is what Escape or a click outside answers, `default` what
/// Enter answers. `done` gets the id of the answer.
pub fn ask(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    choices: &[Choice],
    default: &str,
    cancel: &str,
    done: impl Fn(&str) + 'static,
) {
    let place = |id: &str| choices.iter().position(|c| c.id == id).unwrap_or(0);
    let buttons = choices
        .iter()
        .map(|c| Button::new(c.label, c.look))
        .collect();
    let view = Dialog::new(heading, body, buttons, place(default), place(cancel));
    let ids: Vec<&'static str> = choices.iter().map(|c| c.id).collect();
    present(parent, view, move |chosen, _| {
        if let Some(id) = ids.get(chosen) {
            done(id);
        }
    });
}

/// «Cancelar» and a suggested «ok_label» that Enter answers, around a field.
fn entry(heading: &str, body: &str, ok_label: &str) -> Dialog {
    let buttons = vec![
        Button::new("Cancelar", Kind::Plain),
        Button::new(ok_label, Kind::Suggested),
    ];
    Dialog::new(heading, body, buttons, 1, 0)
}

/// A line of text to fill in. `done` gets it when «OK» is pressed or Enter is.
pub fn ask_text(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    initial: &str,
    ok_label: &str,
    max_len: i32,
    done: impl Fn(String) + 'static,
) {
    let limit = usize::try_from(max_len)
        .ok()
        .filter(|&n| n > 0)
        .unwrap_or(usize::MAX);
    let view = entry(heading, body, ok_label).with_input(initial, false, limit);
    present(parent, view, move |chosen, text| {
        if chosen == 1 {
            done(text);
        }
    });
}

/// A password to type. `done` gets it when «ok_label» is pressed or Enter is; it may be empty.
pub fn ask_secret(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    ok_label: &str,
    done: impl Fn(String) + 'static,
) {
    let view = entry(heading, body, ok_label).with_input("", true, usize::MAX);
    present(parent, view, move |chosen, text| {
        if chosen == 1 {
            done(text);
        }
    });
}

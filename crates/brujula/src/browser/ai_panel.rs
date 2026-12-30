//! The assistant's panel: a column beside the page with the conversation, what the assistant is
//! allowed to see, the questions it asks before it acts, a line to type in and its settings. The
//! view is Nodalia UI's (`brujula_nui::assistant`); this holds it, puts it on screen and waits for
//! the answers. It has no logic of its own: `ai.rs` drives it.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use brujula_core::ai::tasks::Task;
use brujula_core::prefs::AiView;
use brujula_nui::assistant as view;
use brujula_nui::look::Look;
use futures_channel::oneshot;

pub(super) use view::settings::TaskAct;
pub(super) use view::Answer;

use super::*;
use crate::nui::Surface;
use crate::popup::Popup;

type Waiting = RefCell<Option<oneshot::Sender<Answer>>>;

pub(super) struct AiUi {
    /// The whole column; hidden until the assistant is opened. GTK paints its island.
    pub panel: gtk::Box,
    view: Rc<RefCell<view::Assistant>>,
    /// What draws the panel, once it has been opened.
    popup: OnceCell<Rc<Popup>>,
    /// Who waits for the answer to the question on screen.
    waiting: Waiting,
}

/// When a task last ran, in the user's time.
fn when(last_run: u64) -> String {
    glib::DateTime::from_unix_local(i64::try_from(last_run).unwrap_or(0))
        .ok()
        .and_then(|d| d.format("%d/%m %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

impl AiUi {
    pub fn new() -> Self {
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("ndl-island");
        panel.add_css_class("brujula-ai");
        // The page takes what is left.
        panel.set_hexpand(false);
        panel.set_halign(gtk::Align::End);
        panel.set_visible(false);
        Self {
            panel,
            view: Rc::default(),
            popup: OnceCell::new(),
            waiting: RefCell::new(None),
        }
    }

    /// Puts the view in the panel the first time, and gives it the keyboard. `act` is told what
    /// the person does in it.
    pub fn open(&self, look: Look, act: impl Fn(view::Outcome, &Rc<Surface>) + 'static) {
        let popup = self.popup.get_or_init(|| {
            let drawn = self.view.clone();
            let popup = Popup::new(look, move |ui, look| drawn.borrow_mut().ui(ui, look), act);
            tabbar::place(&popup, &self.panel);
            popup.surface.area.set_vexpand(true);
            popup.surface.root.set_size_request(view::WIDTH as i32, -1);
            popup
        });
        self.view.borrow_mut().focus_input();
        popup.show();
    }

    /// Changes what the view shows and draws it again.
    fn tell(&self, change: impl FnOnce(&mut view::Assistant)) {
        change(&mut self.view.borrow_mut());
        if let Some(popup) = self.popup.get() {
            popup.surface.redraw();
        }
    }

    pub fn set_look(&self, look: Look) {
        if let Some(popup) = self.popup.get() {
            popup.set_look(look);
        }
    }

    /// Slides the settings in over the conversation, or the conversation back.
    pub fn show_settings(&self, open: bool) {
        self.tell(|v| v.show_settings(open));
    }

    pub fn set_sees(&self, text: &str) {
        self.tell(|v| v.set_sees(text));
    }

    pub fn set_who(&self, text: &str) {
        self.tell(|v| v.set_who(text));
    }

    pub fn set_busy(&self, busy: bool) {
        self.tell(|v| v.set_busy(busy));
    }

    pub fn add_user(&self, text: &str) {
        self.tell(|v| v.add_user(text));
    }

    /// An answer, with its Markdown (see `brujula_core::ai::markup`).
    pub fn add_assistant(&self, text: &str) {
        self.tell(|v| v.add_assistant(brujula_core::ai::markup::spans(text)));
    }

    /// A line of what the assistant did or was shown: it keeps the user informed.
    pub fn add_note(&self, text: &str) {
        self.tell(|v| v.add_note(text));
    }

    pub fn add_error(&self, text: &str) {
        self.tell(|v| v.add_error(text));
    }

    /// Puts the panel's settings in line with the browser's.
    pub fn sync(&self, ai: &AiView) {
        self.tell(|v| v.settings.sync(&ai.settings, ai.key_set, &ai.status));
    }

    /// Shows the scheduled tasks, each with what it last found.
    pub fn sync_tasks(&self, tasks: &[Task]) {
        let cards = tasks
            .iter()
            .map(|task| view::settings::TaskCard {
                when: when(task.last_run),
                task: task.clone(),
            })
            .collect();
        self.tell(|v| v.settings.sync_tasks(cards));
    }

    /// A line under «Probar la conexión».
    pub fn set_status(&self, text: &str) {
        self.tell(|v| v.settings.set_status(text));
    }

    /// Empties the conversation.
    pub fn clear(&self) {
        self.cancel_question();
        self.tell(view::Assistant::clear);
    }

    /// The assistant asks before it acts. Resolves when the user answers; closing or clearing
    /// the panel answers no.
    pub fn ask(
        &self,
        title: &str,
        detail: &str,
        offer_always: bool,
    ) -> impl std::future::Future<Output = Answer> {
        self.cancel_question();
        let (tx, rx) = oneshot::channel();
        *self.waiting.borrow_mut() = Some(tx);
        self.tell(|v| v.ask(title, detail, offer_always));
        // «Permitir» takes the keyboard.
        if let Some(popup) = self.popup.get() {
            if popup.surface.area.is_mapped() {
                popup.surface.focus();
            }
        }
        async move { rx.await.unwrap_or(Answer::No) }
    }

    /// Hands the answer given on screen to whoever asked.
    pub fn answer(&self, answer: Answer) {
        if let Some(tx) = self.waiting.borrow_mut().take() {
            let _ = tx.send(answer);
        }
    }

    /// Answers «no» to the question that is waiting, if there is one.
    pub fn cancel_question(&self) {
        self.answer(Answer::No);
        self.tell(view::Assistant::cancel_question);
    }
}

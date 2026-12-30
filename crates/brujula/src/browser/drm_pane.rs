// SPDX-License-Identifier: GPL-3.0-or-later
//! A tab shown by the DRM player: the pictures the player draws off screen are painted here, and
//! the mouse and the keyboard over them go back to it. The words of that talk are in
//! `brujula_core::drm_embed`.
//!
//! One player serves every tab of this Brújula. It starts with the first of them and leaves with
//! the last. Reading its pictures and writing to it happen in threads of their own.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::{Rc, Weak};
use std::sync::mpsc;

use brujula_core::drm_embed::{self as talk, Ask, Event, Held, Key, Message};
use brujula_nui::look::Look;
use brujula_nui::notice as view;
use futures_channel::mpsc as fmpsc;
use nodalia_gtk::gtk::{self, gdk, gio, glib, prelude::*, subclass::prelude::*};

use crate::popup::Popup;

/// What comes out of the thread that reads the player.
enum FromPlayer {
    Said(Message),
    /// A picture already in memory: tab, slot, width, height, thousandths of a pixel per point
    /// and the pixels.
    Picture(u32, u32, u32, u32, u32, Vec<u8>),
    /// A picture that could not be read: its slot goes back to the player.
    Lost(u32, u32),
    Gone,
}

/// The process, for as long as a tab uses it.
struct Player {
    to: mpsc::Sender<String>,
    panes: RefCell<HashMap<u32, Weak<Pane>>>,
}

thread_local! {
    static PLAYER: RefCell<Weak<Player>> = const { RefCell::new(Weak::new()) };
    static NEXT: Cell<u32> = const { Cell::new(1) };
}

/// Removes the folders of a Brújula that ended without tidying up: they are memory in use.
fn sweep_frames(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let owner = name
            .to_str()
            .and_then(|n| n.strip_prefix("brujula-drm-"))
            .and_then(|n| n.split('-').next())
            .and_then(|n| n.parse::<u32>().ok());
        if owner.is_some_and(|pid| !Path::new("/proc").join(pid.to_string()).exists()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A folder in memory that only this user can enter.
fn make_frames_dir() -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let base = glib::user_runtime_dir();
    sweep_frames(&base);
    for n in 0..100u32 {
        let dir = base.join(format!("brujula-drm-{}-{n}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("no hay dónde poner la imagen".to_owned())
}

fn read_picture(frames: &Path, id: u32, slot: u32, w: u32, h: u32) -> std::io::Result<Vec<u8>> {
    let len = w as usize * h as usize * 4;
    let mut data = Vec::with_capacity(len);
    std::fs::File::open(frames.join(format!("{id}-{slot}")))?
        .take(len as u64)
        .read_to_end(&mut data)?;
    if data.len() == len {
        Ok(data)
    } else {
        Err(std::io::ErrorKind::UnexpectedEof.into())
    }
}

/// Reads what the player prints until it goes, turning its pictures into memory on the way.
fn listen(out: impl Read, frames: &Path, to: &fmpsc::UnboundedSender<FromPlayer>) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    loop {
        line.clear();
        match out
            .by_ref()
            .take(talk::MAX_LINE)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let Some(message) = std::str::from_utf8(&line).ok().and_then(talk::parse) else {
            continue;
        };
        let said = match message {
            Message::Tab(id, Event::Frame { slot, w, h, scale }) => {
                match read_picture(frames, id, slot, w, h) {
                    Ok(data) => FromPlayer::Picture(id, slot, w, h, scale, data),
                    Err(_) => FromPlayer::Lost(id, slot),
                }
            }
            other => FromPlayer::Said(other),
        };
        if to.unbounded_send(said).is_err() {
            return;
        }
    }
}

impl Player {
    /// The one running, or a new one.
    fn get(start: &dyn Fn(&Path) -> Result<Command, String>) -> Result<Rc<Self>, String> {
        if let Some(p) = PLAYER.with(|p| p.borrow().upgrade()) {
            return Ok(p);
        }
        let frames = make_frames_dir()?;
        let spawned = start(&frames).and_then(|mut command| {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())
        });
        let mut child = match spawned {
            Ok(child) => child,
            Err(why) => {
                let _ = std::fs::remove_dir_all(&frames);
                return Err(why);
            }
        };
        let (to, asks) = mpsc::channel::<String>();
        let (said, mut hears) = fmpsc::unbounded();
        if let Some(mut stdin) = child.stdin.take() {
            // The player leaves when this ends, which is when nothing holds `to` any more.
            std::thread::spawn(move || {
                while let Ok(line) = asks.recv() {
                    if writeln!(stdin, "{line}").is_err() {
                        return;
                    }
                }
            });
        }
        let stdout = child.stdout.take();
        let alive = Rc::new(Self {
            to,
            panes: RefCell::new(HashMap::new()),
        });
        std::thread::spawn(move || {
            if let Some(stdout) = stdout {
                listen(stdout, &frames, &said);
            }
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&frames);
            let _ = said.unbounded_send(FromPlayer::Gone);
        });
        let this = Rc::downgrade(&alive);
        glib::spawn_future_local(async move {
            while let Ok(what) = hears.recv().await {
                let Some(player) = this.upgrade() else { return };
                player.hear(what);
            }
        });
        PLAYER.with(|p| *p.borrow_mut() = Rc::downgrade(&alive));
        Ok(alive)
    }

    fn ask(&self, id: u32, ask: &Ask) {
        let _ = self.to.send(talk::line(id, ask));
    }

    fn pane(&self, id: u32) -> Option<Rc<Pane>> {
        self.panes.borrow().get(&id).and_then(Weak::upgrade)
    }

    fn all(&self) -> Vec<Rc<Pane>> {
        self.panes
            .borrow()
            .values()
            .filter_map(Weak::upgrade)
            .collect()
    }

    fn hear(&self, what: FromPlayer) {
        match what {
            FromPlayer::Picture(id, slot, w, h, scale, data) => {
                if let Some(pane) = self.pane(id) {
                    pane.paint(w, h, scale, data);
                }
                self.ask(id, &Ask::Ack(slot));
            }
            FromPlayer::Lost(id, slot) => self.ask(id, &Ask::Ack(slot)),
            FromPlayer::Said(Message::Ready(widevine)) => {
                if !widevine.is_empty() {
                    if let Some(pane) = self.all().first() {
                        (pane.tell)(Told::NoWidevine);
                    }
                }
            }
            FromPlayer::Said(Message::Tab(id, event)) => {
                if let Some(pane) = self.pane(id) {
                    pane.hear(event);
                }
            }
            FromPlayer::Gone => {
                // Nobody else may find the one that went.
                PLAYER.with(|p| *p.borrow_mut() = Weak::new());
                for pane in self.all() {
                    pane.gone();
                }
            }
        }
    }
}

mod imp {
    use super::*;

    /// Paints the last picture at its own size, over black.
    #[derive(Default)]
    pub struct Surface {
        pub texture: RefCell<Option<gdk::Texture>>,
        /// Pixels per point of the picture.
        pub scale: Cell<f64>,
        #[allow(clippy::type_complexity)]
        pub resized: RefCell<Option<Box<dyn Fn(i32, i32)>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Surface {
        const NAME: &'static str = "BrujulaDrmSurface";
        type Type = super::Surface;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Surface {}

    impl WidgetImpl for Surface {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if let Some(f) = self.resized.borrow().as_ref() {
                f(width, height);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            let all = gtk::graphene::Rect::new(0.0, 0.0, w, h);
            snapshot.append_color(&gdk::RGBA::BLACK, &all);
            if let Some(texture) = self.texture.borrow().as_ref() {
                let scale = self.scale.get().max(0.1) as f32;
                let picture = gtk::graphene::Rect::new(
                    0.0,
                    0.0,
                    texture.width() as f32 / scale,
                    texture.height() as f32 / scale,
                );
                snapshot.push_clip(&all);
                snapshot.append_texture(texture, &picture);
                snapshot.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct Surface(ObjectSubclass<imp::Surface>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// What a pane tells its window.
pub(super) enum Told {
    Page(Event),
    /// Widevine could not be prepared: protected video will not play.
    NoWidevine,
    /// The person wants the page back in Brújula's own engine.
    Leave,
}

/// Starts the player with the folder of its pictures.
pub(super) type Start = Rc<dyn Fn(&Path) -> Result<Command, String>>;

/// One tab of the player.
pub(super) struct Pane {
    pub root: gtk::Overlay,
    surface: Surface,
    /// The card with what is being done or what went wrong, which Nodalia UI draws.
    status: gtk::Box,
    state: Rc<RefCell<view::State>>,
    look: RefCell<Look>,
    says: OnceCell<Rc<Popup>>,
    id: Cell<u32>,
    player: RefCell<Option<Rc<Player>>>,
    start: Start,
    tell: Box<dyn Fn(Told)>,
    private: bool,
    url: RefCell<String>,
    pub back: Cell<bool>,
    pub forward: Cell<bool>,
    pub loading: Cell<bool>,
    fullscreen: Cell<bool>,
    muted: Cell<bool>,
    zoom: Cell<f64>,
    failed: Cell<bool>,
    im: gtk::IMMulticontext,
    pointer: Cell<(i32, i32)>,
    buttons: Cell<(bool, bool, bool)>,
    /// The size last asked for, and the timer that asks for the next one.
    size: Cell<(i32, i32)>,
    resize: RefCell<Option<glib::SourceId>>,
}

/// What the card's padding and the air around it take from the width of the page.
const PADDING: i32 = 76;

/// How long a new size has to hold before the page is laid out again.
const RESIZE_WAIT: std::time::Duration = std::time::Duration::from_millis(60);

impl Pane {
    pub(super) fn new(
        url: &str,
        private: bool,
        muted: bool,
        zoom: f64,
        look: Look,
        start: Start,
        tell: Box<dyn Fn(Told)>,
    ) -> Rc<Self> {
        let surface: Surface = glib::Object::new();
        surface.set_hexpand(true);
        surface.set_vexpand(true);
        surface.set_focusable(true);
        surface.set_overflow(gtk::Overflow::Hidden);
        let status = gtk::Box::new(gtk::Orientation::Vertical, 0);
        status.add_css_class("brujula-drm-status");
        status.set_halign(gtk::Align::Center);
        status.set_valign(gtk::Align::Center);
        let root = gtk::Overlay::new();
        root.add_css_class("brujula-drm");
        root.set_child(Some(&surface));
        root.add_overlay(&status);
        let pane = Rc::new(Self {
            root,
            surface,
            status,
            state: Rc::default(),
            look: RefCell::new(look),
            says: OnceCell::new(),
            id: Cell::new(0),
            player: RefCell::new(None),
            start,
            tell,
            private,
            url: RefCell::new(url.to_owned()),
            back: Cell::new(false),
            forward: Cell::new(false),
            loading: Cell::new(true),
            fullscreen: Cell::new(false),
            muted: Cell::new(muted),
            zoom: Cell::new(zoom),
            failed: Cell::new(false),
            im: gtk::IMMulticontext::new(),
            pointer: Cell::new((0, 0)),
            buttons: Cell::new((false, false, false)),
            size: Cell::new((0, 0)),
            resize: RefCell::new(None),
        });
        pane.draw_status();
        pane.say_starting();
        pane.wire();
        pane
    }

    /// Makes what draws the card over the page.
    fn draw_status(self: &Rc<Self>) {
        let state = self.state.clone();
        let this = Rc::downgrade(self);
        let popup = Popup::new(
            self.look.borrow().clone(),
            move |ui, look| state.borrow().ui(ui, look),
            move |choice, _| {
                let Some(p) = this.upgrade() else { return };
                match choice {
                    view::Choice::Retry => p.retry(),
                    view::Choice::Leave => (p.tell)(Told::Leave),
                }
            },
        );
        popup.placed();
        popup.surface.root.set_hexpand(false);
        self.status.append(&popup.surface.root);
        let _ = self.says.set(popup);
    }

    /// Takes the window's light or dark and the person's accent.
    pub(super) fn set_look(&self, look: Look) {
        if let Some(popup) = self.says.get() {
            popup.set_look(look.clone());
        }
        *self.look.borrow_mut() = look;
    }

    /// Puts `text` in the card, sized for the room there is.
    fn say(&self, text: String, busy: bool) {
        let state = view::State { text, busy };
        let width = self.surface.width();
        let room = if width > PADDING {
            width - PADDING
        } else {
            i32::MAX
        };
        let size = state.size(&view::Ruler::new(), &self.look.borrow(), room as f32);
        *self.state.borrow_mut() = state;
        if let Some(popup) = self.says.get() {
            popup.set_size(size);
            popup.surface.redraw();
        }
        self.status.set_visible(true);
    }

    fn say_starting(&self) {
        self.failed.set(false);
        self.say("Preparando el reproductor…".to_owned(), true);
    }

    fn say_failed(&self, why: &str) {
        self.failed.set(true);
        self.say(format!("No se pudo mostrar la página: {why}"), false);
    }

    fn hide_status(&self) {
        self.failed.set(false);
        let had_keyboard = self.says.get().is_some_and(|p| p.surface.area.has_focus());
        self.status.set_visible(false);
        if had_keyboard {
            self.surface.grab_focus();
        }
    }

    pub(super) fn ask(&self, ask: &Ask) {
        if let Some(p) = self.player.borrow().as_ref() {
            p.ask(self.id.get(), ask);
        }
    }

    /// Opens the page once the tab has a size to be drawn at.
    fn open(self: &Rc<Self>, w: i32, h: i32) {
        let player = match Player::get(&*self.start) {
            Ok(p) => p,
            Err(why) => {
                self.say_failed(&why);
                return;
            }
        };
        let id = NEXT.with(|n| n.replace(n.get().wrapping_add(1)));
        let scale = self
            .surface
            .native()
            .and_then(|n| n.surface())
            .map_or(1.0, |s| s.scale());
        self.id.set(id);
        self.surface.imp().scale.set(scale);
        self.size.set((w, h));
        player.panes.borrow_mut().insert(id, Rc::downgrade(self));
        player.ask(
            id,
            &Ask::Open(talk::Open {
                url: self.url.borrow().clone(),
                w,
                h,
                scale,
                private: self.private,
            }),
        );
        *self.player.borrow_mut() = Some(player);
        if self.muted.get() {
            self.ask(&Ask::Mute(true));
        }
        if (self.zoom.get() - 1.0).abs() > 0.001 {
            self.ask(&Ask::Zoom(self.zoom.get()));
        }
        if self.surface.has_focus() {
            self.ask(&Ask::Focus);
        }
    }

    fn retry(self: &Rc<Self>) {
        self.say_starting();
        if self.player.borrow().is_some() {
            let url = self.url.borrow().clone();
            self.ask(&Ask::Load(url));
        } else {
            self.open(self.surface.width(), self.surface.height());
        }
    }

    /// The tab was given another size: the first one opens the page.
    fn resized(self: &Rc<Self>, w: i32, h: i32) {
        if w < 1 || h < 1 || self.size.get() == (w, h) || self.resize.borrow().is_some() {
            return;
        }
        let this = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(RESIZE_WAIT, move || {
            let Some(p) = this.upgrade() else { return };
            p.resize.replace(None);
            let (w, h) = (p.surface.width(), p.surface.height());
            if p.player.borrow().is_none() {
                if !p.failed.get() {
                    p.open(w, h);
                }
            } else if p.size.replace((w, h)) != (w, h) {
                p.ask(&Ask::Size(w, h));
            }
        });
        *self.resize.borrow_mut() = Some(source);
    }

    fn paint(&self, w: u32, h: u32, scale: u32, data: Vec<u8>) {
        let texture = gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &glib::Bytes::from_owned(data),
            w as usize * 4,
        );
        self.surface.imp().scale.set(f64::from(scale) / 1000.0);
        self.surface.imp().texture.replace(Some(texture.upcast()));
        self.surface.queue_draw();
        if !self.failed.get() && self.status.is_visible() {
            self.hide_status();
        }
    }

    fn hear(&self, event: Event) {
        match &event {
            Event::Page {
                url, back, forward, ..
            } => {
                *self.url.borrow_mut() = url.clone();
                self.back.set(*back);
                self.forward.set(*forward);
            }
            Event::Loading(on) => {
                self.loading.set(*on);
                if *on && self.failed.get() {
                    self.hide_status();
                }
            }
            Event::Failed(why) => {
                self.loading.set(false);
                self.say_failed(why);
            }
            Event::Cursor(name) => self.surface.set_cursor_from_name(Some(name)),
            Event::Fullscreen(on) => self.fullscreen.set(*on),
            Event::Copied(text) => self.surface.clipboard().set_text(text),
            _ => {}
        }
        (self.tell)(Told::Page(event));
    }

    /// The process ended without being asked to.
    fn gone(&self) {
        self.player.replace(None);
        self.loading.set(false);
        self.say_failed("el reproductor se cerró");
        if self.fullscreen.replace(false) {
            (self.tell)(Told::Page(Event::Fullscreen(false)));
        }
        (self.tell)(Told::Page(Event::Loading(false)));
        (self.tell)(Told::Page(Event::Audible(false)));
    }

    pub(super) fn url(&self) -> String {
        self.url.borrow().clone()
    }

    pub(super) fn load(&self, url: &str) {
        *self.url.borrow_mut() = url.to_owned();
        self.ask(&Ask::Load(url.to_owned()));
    }

    pub(super) fn set_muted(&self, on: bool) {
        self.muted.set(on);
        self.ask(&Ask::Mute(on));
    }

    pub(super) fn set_zoom(&self, factor: f64) {
        self.zoom.set(factor);
        self.ask(&Ask::Zoom(factor));
    }

    pub(super) fn focus(&self) {
        self.surface.grab_focus();
    }

    fn held(&self, state: gdk::ModifierType) -> Held {
        let (left, middle, right) = self.buttons.get();
        Held {
            shift: state.contains(gdk::ModifierType::SHIFT_MASK),
            control: state.contains(gdk::ModifierType::CONTROL_MASK),
            alt: state.contains(gdk::ModifierType::ALT_MASK),
            left,
            middle,
            right,
        }
    }

    fn wire(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        *self.surface.imp().resized.borrow_mut() = Some(Box::new(move |w, h| {
            if let Some(p) = this.upgrade() {
                p.resized(w, h);
            }
        }));
        let this = Rc::downgrade(self);
        self.surface.connect_map(move |_| {
            if let Some(p) = this.upgrade() {
                p.ask(&Ask::Show(true));
            }
        });
        let this = Rc::downgrade(self);
        self.surface.connect_unmap(move |_| {
            if let Some(p) = this.upgrade() {
                p.ask(&Ask::Show(false));
            }
        });
        self.wire_pointer();
        self.wire_keys();
    }

    fn wire_pointer(self: &Rc<Self>) {
        let motion = gtk::EventControllerMotion::new();
        let this = Rc::downgrade(self);
        motion.connect_motion(move |c, x, y| {
            if let Some(p) = this.upgrade() {
                let at = (x.floor() as i32, y.floor() as i32);
                if p.pointer.replace(at) != at {
                    p.ask(&Ask::MouseMove(at.0, at.1, p.held(c.current_event_state())));
                }
            }
        });
        let this = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(p) = this.upgrade() {
                p.ask(&Ask::MouseLeave);
            }
        });
        self.surface.add_controller(motion);

        for button in [
            gdk::BUTTON_PRIMARY,
            gdk::BUTTON_MIDDLE,
            gdk::BUTTON_SECONDARY,
        ] {
            let click = gtk::GestureClick::new();
            click.set_button(button);
            let this = Rc::downgrade(self);
            click.connect_pressed(move |g, n, x, y| {
                if let Some(p) = this.upgrade() {
                    p.surface.grab_focus();
                    p.button(button, true, n, x, y, g.current_event_state());
                }
            });
            let this = Rc::downgrade(self);
            click.connect_released(move |g, n, x, y| {
                if let Some(p) = this.upgrade() {
                    p.button(button, false, n, x, y, g.current_event_state());
                }
            });
            // A press that something else took still has to end for the page.
            let this = Rc::downgrade(self);
            click.connect_cancel(move |g, _| {
                if let Some(p) = this.upgrade() {
                    let (x, y) = p.pointer.get();
                    let state = g.current_event_state();
                    p.button(button, false, 1, f64::from(x), f64::from(y), state);
                }
            });
            self.surface.add_controller(click);
        }

        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::KINETIC,
        );
        let this = Rc::downgrade(self);
        scroll.connect_scroll(move |c, dx, dy| {
            let Some(p) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let state = c.current_event_state();
            if state.contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            let precise = c.unit() == gdk::ScrollUnit::Surface;
            // A notch of the wheel is what Chromium moves on Linux.
            let step = if precise { 1.0 } else { 53.0 };
            let (x, y) = p.pointer.get();
            p.ask(&Ask::Wheel(
                x,
                y,
                dx * step,
                dy * step,
                precise,
                p.held(state),
            ));
            glib::Propagation::Stop
        });
        self.surface.add_controller(scroll);
    }

    fn button(&self, button: u32, down: bool, n: i32, x: f64, y: f64, state: gdk::ModifierType) {
        let mut b = self.buttons.get();
        let which = match button {
            gdk::BUTTON_MIDDLE => &mut b.1,
            gdk::BUTTON_SECONDARY => &mut b.2,
            _ => &mut b.0,
        };
        if *which == down {
            return;
        }
        *which = down;
        self.buttons.set(b);
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        self.ask(&Ask::Button(button, down, x, y, n.max(1), self.held(state)));
    }

    fn wire_keys(self: &Rc<Self>) {
        self.im.set_client_widget(Some(&self.surface));
        let this = Rc::downgrade(self);
        self.im.connect_commit(move |_, text| {
            if let Some(p) = this.upgrade() {
                p.typed(text);
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(p) = this.upgrade() {
                p.im.focus_in();
                p.ask(&Ask::Focus);
            }
        });
        let this = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(p) = this.upgrade() {
                p.im.focus_out();
            }
        });
        self.surface.add_controller(focus);

        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |c, key, _, state| {
            this.upgrade().map_or(glib::Propagation::Proceed, |p| {
                p.pressed(c.current_event().as_ref(), key, state)
            })
        });
        let this = Rc::downgrade(self);
        keys.connect_key_released(move |c, key, _, state| {
            let Some(p) = this.upgrade() else { return };
            if let Some(event) = c.current_event() {
                p.im.filter_keypress(&event);
            }
            if let Some(code) = key.name().and_then(|n| talk::named_key(&n)) {
                p.ask(&Ask::Key(Key::Up, code.to_owned(), p.held(state)));
            }
        });
        self.surface.add_controller(keys);
    }

    fn pressed(
        &self,
        event: Option<&gdk::Event>,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let held = self.held(state);
        if held.control && !held.alt {
            // The keys of the clipboard are the page's; every other one is Brújula's.
            match key.to_lower() {
                gdk::Key::c => self.ask(&Ask::Copy { cut: false }),
                gdk::Key::x => self.ask(&Ask::Copy { cut: true }),
                gdk::Key::v => self.paste(),
                gdk::Key::a => self.ask(&Ask::Edit("selectAll")),
                gdk::Key::z if held.shift => self.ask(&Ask::Edit("redo")),
                gdk::Key::z => self.ask(&Ask::Edit("undo")),
                _ => return glib::Propagation::Proceed,
            }
            return glib::Propagation::Stop;
        }
        if held.control || held.alt {
            return glib::Propagation::Proceed;
        }
        if key == gdk::Key::Escape && self.fullscreen.get() {
            self.ask(&Ask::LeaveFullscreen);
            return glib::Propagation::Stop;
        }
        // The input method first: it may be in the middle of an accent.
        if event.is_some_and(|e| self.im.filter_keypress(e)) {
            return glib::Propagation::Stop;
        }
        if let Some(code) = key.name().and_then(|n| talk::named_key(&n)) {
            self.ask(&Ask::Key(Key::Down, code.to_owned(), held));
            if code == "Enter" {
                self.ask(&Ask::Key(Key::Char, code.to_owned(), held));
            }
            return glib::Propagation::Stop;
        }
        match key.to_unicode().filter(|c| !c.is_control()) {
            Some(c) => {
                self.typed(c.encode_utf8(&mut [0; 4]));
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    }

    /// Text from the keyboard. One plain letter is also a key: players use them (space, f, m…).
    fn typed(&self, text: &str) {
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_graphic() || c == ' ' => {
                let held = Held {
                    shift: c.is_ascii_uppercase(),
                    ..Held::default()
                };
                let code = if c == ' ' {
                    "Space".to_owned()
                } else {
                    c.to_string()
                };
                self.ask(&Ask::Key(Key::Down, code.clone(), held));
                self.ask(&Ask::Key(Key::Char, c.to_string(), held));
                self.ask(&Ask::Key(Key::Up, code, held));
            }
            (Some(_), _) => self.ask(&Ask::Text(text.to_owned())),
            (None, _) => {}
        }
    }

    fn paste(self: &Pane) {
        let Some(player) = self.player.borrow().clone() else {
            return;
        };
        let id = self.id.get();
        self.surface
            .clipboard()
            .read_text_async(gio::Cancellable::NONE, move |text| {
                if let Ok(Some(text)) = text {
                    player.ask(id, &Ask::Text(text.to_string()));
                }
            });
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        if let Some(source) = self.resize.borrow_mut().take() {
            source.remove();
        }
        self.im.set_client_widget(gtk::Widget::NONE);
        self.ask(&Ask::Close);
        if let Some(p) = self.player.borrow_mut().take() {
            p.panes.borrow_mut().remove(&self.id.get());
        }
    }
}

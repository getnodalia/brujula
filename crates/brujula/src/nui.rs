// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalia UI inside the browser's window. The web page is WebKitGTK's, which lives in a GTK
//! window; this is a GTK area that Nodalia UI draws into with OpenGL, beside the page or over
//! it, and that hands Nodalia UI the pointer, the keyboard, the input method and the clipboard.
//!
//! The views themselves are in `brujula-nui` and know nothing about GTK.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::raw::c_void;
use std::rc::Rc;
use std::sync::Arc;

use brujula_nui::field::Edit;
use egui::accesskit::{Action, ActionRequest, TreeId, TreeUpdate};
use egui::{pos2, vec2, Event, Modifiers, Pos2};
use egui_glow::glow;
use nodalia_gtk::gtk::{self, gdk, gdk_pixbuf::Pixbuf, glib, prelude::*};

use crate::a11y::{self, Mirror};

/// What has to be done again on a new context.
type Renewed = Box<dyn Fn(&egui::Context)>;

/// Builds the frame: the view, and what the person did in it.
type Draw = Box<dyn FnMut(&mut egui::Ui)>;

pub struct Surface {
    pub area: gtk::GLArea,
    /// The area, with what a screen reader reads over it. It is what goes in the window.
    pub root: gtk::Overlay,
    mirror: RefCell<Option<Mirror>>,
    /// Made anew when the graphics context goes, so everything is uploaded again.
    ctx: RefCell<egui::Context>,
    fonts: egui::FontDefinitions,
    /// Told of each new context: the look and the pictures of the old one are gone.
    renewed: RefCell<Option<Renewed>>,
    painter: RefCell<Option<egui_glow::Painter>>,
    events: RefCell<Vec<Event>>,
    modifiers: Cell<Modifiers>,
    pointer: Cell<Pos2>,
    /// The last press of a button, as GDK told it.
    press: RefCell<Option<gdk::Event>>,
    /// The size of the drawing buffer, in pixels.
    pixels: Cell<(i32, i32)>,
    started: std::time::Instant,
    im: gtk::IMMulticontext,
    composing: Cell<bool>,
    /// A frame that is already waiting to be asked for.
    timer: RefCell<Option<glib::SourceId>>,
    draw: RefCell<Draw>,
}

impl Surface {
    /// An area that draws `draw` with the fonts `fonts`.
    pub fn new(
        fonts: egui::FontDefinitions,
        draw: impl FnMut(&mut egui::Ui) + 'static,
    ) -> Rc<Self> {
        let area = gtk::GLArea::builder()
            .focusable(true)
            .auto_render(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        let root = gtk::Overlay::new();
        root.set_child(Some(&area));
        let this = Rc::new(Self {
            area,
            root,
            mirror: RefCell::new(None),
            ctx: RefCell::new(context(&fonts)),
            fonts,
            renewed: RefCell::new(None),
            painter: RefCell::new(None),
            events: RefCell::new(Vec::new()),
            modifiers: Cell::new(Modifiers::NONE),
            pointer: Cell::new(Pos2::ZERO),
            press: RefCell::new(None),
            pixels: Cell::new((0, 0)),
            started: std::time::Instant::now(),
            im: gtk::IMMulticontext::new(),
            composing: Cell::new(false),
            timer: RefCell::new(None),
            draw: RefCell::new(Box::new(draw)),
        });
        this.wire_drawing();
        this.wire_pointer();
        this.wire_keyboard();
        this
    }

    /// The context in use. It is another one once the area has been taken out of the window.
    pub fn context(&self) -> egui::Context {
        self.ctx.borrow().clone()
    }

    /// Calls `then` with every context that replaces the one in use.
    pub fn on_renewed(&self, then: impl Fn(&egui::Context) + 'static) {
        *self.renewed.borrow_mut() = Some(Box::new(then));
    }

    /// Draws again on the next frame.
    pub fn redraw(&self) {
        self.area.queue_render();
    }

    /// Gives back the graphics context, its buffers and what was uploaded to it, while the area
    /// is not on screen. They are made again when it next shows.
    pub fn release(&self) {
        if self.area.is_mapped() {
            return;
        }
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.remove();
        }
        self.area.unrealize();
    }

    /// Drops the input still waiting, which belongs to what was on screen before.
    pub fn forget(&self) {
        self.events.borrow_mut().clear();
    }

    /// The last press of a button here.
    pub fn press(&self) -> Option<gdk::Event> {
        self.press.borrow().clone()
    }

    /// Where the pointer was last here.
    pub fn pointer(&self) -> Pos2 {
        self.pointer.get()
    }

    /// Releases the pointer: something else has it, and the release will not be heard here.
    pub fn let_go(self: &Rc<Self>) {
        let at = self.pointer.get();
        self.button(1, (f64::from(at.x), f64::from(at.y)), false);
        self.push(Event::PointerGone);
    }

    /// Takes the keyboard.
    pub fn focus(&self) {
        self.area.grab_focus();
    }

    /// Does what the menu of a text field asked for, in the field that has the keyboard.
    pub fn edit(self: &Rc<Self>, edit: Edit) {
        match edit {
            Edit::Cut => self.push(Event::Cut),
            Edit::Copy => self.push(Event::Copy),
            Edit::Paste => self.paste(),
            Edit::SelectAll => {
                let ctrl = Modifiers {
                    ctrl: true,
                    command: true,
                    ..Modifiers::NONE
                };
                self.push(key_event(egui::Key::A, true, ctrl));
                self.push(key_event(egui::Key::A, false, ctrl));
            }
        }
    }

    fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
        self.redraw();
    }

    fn wire_drawing(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.area.connect_resize(move |_, width, height| {
            if let Some(s) = this.upgrade() {
                s.pixels.set((width, height));
            }
        });
        let this = Rc::downgrade(self);
        self.area.connect_render(move |area, _| {
            if let Some(s) = this.upgrade() {
                s.render(area);
            }
            glib::Propagation::Stop
        });
        let this = Rc::downgrade(self);
        self.area.connect_unrealize(move |area| {
            let Some(s) = this.upgrade() else { return };
            area.make_current();
            let painter = s.painter.borrow_mut().take();
            if let Some(mut painter) = painter {
                painter.destroy();
                // The context believes its glyphs and pictures are on the card. A new one
                // sends them again to the next painter.
                let fresh = context(&s.fonts);
                s.ctx.replace(fresh.clone());
                if let Some(renewed) = s.renewed.borrow().as_ref() {
                    renewed(&fresh);
                }
            }
        });
        // Not auto-rendered, so showing it has to ask for the first frame.
        self.area.connect_map(|area| area.queue_render());
    }

    fn render(self: &Rc<Self>, area: &gtk::GLArea) {
        if let Some(error) = area.error() {
            eprintln!("brujula: no hay OpenGL para la interfaz: {error}");
            return;
        }
        if self.painter.borrow().is_none() {
            match make_painter() {
                Ok(painter) => *self.painter.borrow_mut() = Some(painter),
                Err(why) => {
                    eprintln!("brujula: no se pudo dibujar la interfaz: {why}");
                    return;
                }
            }
        }
        let (width, height) = self.pixels.get();
        let (points_w, points_h) = (area.width(), area.height());
        if width <= 0 || height <= 0 || points_w <= 0 || points_h <= 0 {
            return;
        }
        // The buffer may be scaled by a fraction, so the scale is what the two sizes say.
        let scale = width as f32 / points_w as f32;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                vec2(points_w as f32, points_h as f32),
            )),
            time: Some(self.started.elapsed().as_secs_f64()),
            events: std::mem::take(&mut *self.events.borrow_mut()),
            focused: area.has_focus(),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let Ok(mut draw) = self.draw.try_borrow_mut() else {
            return;
        };
        let ctx = self.context();
        let reading = a11y::screen_reader();
        if reading {
            ctx.enable_accesskit();
        }
        let mut output = ctx.run_ui(input, |ui| draw(ui));
        drop(draw);
        self.say(reading, output.platform_output.accesskit_update.take());

        let shapes = std::mem::take(&mut output.shapes);
        let triangles = ctx.tessellate(shapes, output.pixels_per_point);
        if let Some(painter) = self.painter.borrow_mut().as_mut() {
            let size = [width as u32, height as u32];
            painter.clear(size, [0.0; 4]);
            painter.paint_and_update_textures(
                size,
                output.pixels_per_point,
                &triangles,
                &mut output.textures_delta,
            );
        }

        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay);
        self.obey(output.platform_output);
        if let Some(delay) = delay {
            self.later(delay);
        }
    }

    /// Keeps the widgets of the screen reader as the frame just drawn, or takes them away.
    fn say(self: &Rc<Self>, reading: bool, tree: Option<TreeUpdate>) {
        if !reading {
            if let Some(mirror) = self.mirror.borrow_mut().take() {
                self.root.remove_overlay(&mirror.layer);
                self.context().disable_accesskit();
            }
            return;
        }
        let Some(tree) = tree else { return };
        let this = Rc::downgrade(self);
        // Widgets cannot change while the frame is being drawn.
        glib::idle_add_local_once(move || {
            let Some(s) = this.upgrade() else { return };
            if s.mirror.borrow().is_none() {
                let this = Rc::downgrade(&s);
                let mirror = Mirror::new(move |target_node| {
                    if let Some(s) = this.upgrade() {
                        s.push(Event::AccessKitActionRequest(ActionRequest {
                            action: Action::Click,
                            target_tree: TreeId::ROOT,
                            target_node,
                            data: None,
                        }));
                    }
                });
                s.root.add_overlay(&mirror.layer);
                *s.mirror.borrow_mut() = Some(mirror);
            }
            let mirror = s.mirror.borrow();
            if let Some(mirror) = mirror.as_ref() {
                mirror.show(&tree, &s.area);
            }
        });
    }

    /// Asks for the frame Nodalia UI wants, now or after a while.
    fn later(self: &Rc<Self>, delay: std::time::Duration) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.remove();
        }
        if delay.is_zero() {
            // An animation: the next frame of the screen, not as fast as the loop goes.
            self.area.add_tick_callback(|area, _| {
                area.queue_render();
                glib::ControlFlow::Break
            });
        } else if delay < std::time::Duration::from_secs(3600) {
            let this = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(delay, move || {
                if let Some(s) = this.upgrade() {
                    s.timer.borrow_mut().take();
                    s.redraw();
                }
            });
            *self.timer.borrow_mut() = Some(timer);
        }
    }

    fn obey(&self, platform: egui::PlatformOutput) {
        for command in platform.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.area.clipboard().set_text(&text);
            }
        }
        self.area
            .set_cursor_from_name(Some(cursor_name(platform.cursor_icon)));
        if let Some(ime) = platform.ime {
            let r = ime.cursor_rect;
            self.im.set_cursor_location(&gdk::Rectangle::new(
                r.min.x as i32,
                r.min.y as i32,
                r.width() as i32,
                r.height() as i32,
            ));
        }
    }

    fn button(self: &Rc<Self>, button: u32, at: (f64, f64), pressed: bool) {
        let button = match button {
            1 => egui::PointerButton::Primary,
            2 => egui::PointerButton::Middle,
            3 => egui::PointerButton::Secondary,
            _ => return,
        };
        let pos = pos2(at.0 as f32, at.1 as f32);
        self.pointer.set(pos);
        self.push(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: self.modifiers.get(),
        });
    }

    /// Says a press is a finger's, so lists scroll under it instead of dragging their rows.
    fn touch(self: &Rc<Self>, gesture: &gtk::GestureDrag, at: (f64, f64), phase: egui::TouchPhase) {
        let finger = gesture
            .current_event_device()
            .is_some_and(|d| d.source() == gdk::InputSource::Touchscreen);
        if finger {
            self.push(Event::Touch {
                device_id: egui::TouchDeviceId(0),
                id: egui::TouchId(0),
                phase,
                pos: pos2(at.0 as f32, at.1 as f32),
                force: None,
            });
        }
    }

    fn wire_pointer(self: &Rc<Self>) {
        // Only what happens on the area itself: a popover opened from it is its child, and what
        // is pressed in one would otherwise reach here too and take the keyboard from it.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Target);
        let this = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(s) = this.upgrade() {
                let pos = pos2(x as f32, y as f32);
                s.pointer.set(pos);
                s.push(Event::PointerMoved(pos));
            }
        });
        let this = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(s) = this.upgrade() {
                s.push(Event::PointerGone);
            }
        });
        self.area.add_controller(motion);

        // A drag gesture sees every press and its release, however far the pointer went.
        let drag = gtk::GestureDrag::new();
        drag.set_button(0);
        drag.set_propagation_phase(gtk::PropagationPhase::Target);
        let this = Rc::downgrade(self);
        drag.connect_drag_begin(move |g, x, y| {
            if let Some(s) = this.upgrade() {
                s.modifiers.set(modifiers(g.current_event_state()));
                s.press.replace(g.current_event());
                s.focus();
                s.touch(g, (x, y), egui::TouchPhase::Start);
                s.button(g.current_button(), (x, y), true);
            }
        });
        let this = Rc::downgrade(self);
        drag.connect_drag_end(move |g, dx, dy| {
            if let Some(s) = this.upgrade() {
                if let Some((x, y)) = g.start_point() {
                    s.button(g.current_button(), (x + dx, y + dy), false);
                    s.touch(g, (x + dx, y + dy), egui::TouchPhase::End);
                }
            }
        });
        self.area.add_controller(drag);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        scroll.set_propagation_phase(gtk::PropagationPhase::Target);
        let this = Rc::downgrade(self);
        scroll.connect_scroll(move |c, dx, dy| {
            let Some(s) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let wheel = c.unit() == gdk::ScrollUnit::Wheel;
            s.push(Event::MouseWheel {
                unit: if wheel {
                    egui::MouseWheelUnit::Line
                } else {
                    egui::MouseWheelUnit::Point
                },
                delta: vec2(-dx as f32, -dy as f32),
                phase: egui::TouchPhase::Move,
                source: if wheel {
                    egui::MouseWheelSource::Wheel
                } else {
                    egui::MouseWheelSource::Unknown
                },
                modifiers: modifiers(c.current_event_state()),
            });
            glib::Propagation::Stop
        });
        self.area.add_controller(scroll);
    }

    fn wire_keyboard(self: &Rc<Self>) {
        self.im.set_client_widget(Some(&self.area));
        let this = Rc::downgrade(self);
        self.im.connect_commit(move |_, text| {
            let Some(s) = this.upgrade() else { return };
            if s.composing.replace(false) {
                s.push(Event::Ime(egui::ImeEvent::Commit(text.to_owned())));
            } else {
                s.push(Event::Text(text.to_owned()));
            }
        });
        let this = Rc::downgrade(self);
        self.im.connect_preedit_changed(move |im| {
            let Some(s) = this.upgrade() else { return };
            let text = im.preedit_string().0.to_string();
            if !text.is_empty() || s.composing.get() {
                s.composing.set(!text.is_empty());
                s.push(Event::Ime(egui::ImeEvent::Preedit {
                    text,
                    active_range_chars: None,
                }));
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&self.im));
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(s) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // A popover opened from the area is its child: its keys are its own.
            if !s.area.is_focus() {
                return glib::Propagation::Proceed;
            }
            s.key(key, state, true)
        });
        let this = Rc::downgrade(self);
        keys.connect_key_released(move |_, key, _, state| {
            if let Some(s) = this.upgrade() {
                s.key(key, state, false);
            }
        });
        self.area.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(s) = this.upgrade() {
                s.im.focus_in();
                s.push(Event::WindowFocused(true));
            }
        });
        let this = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(s) = this.upgrade() {
                s.im.focus_out();
                s.push(Event::WindowFocused(false));
            }
        });
        self.area.add_controller(focus);
    }

    /// Hands a key on. Keys the interface has no use for go on to the window's shortcuts.
    fn key(
        self: &Rc<Self>,
        key: gdk::Key,
        state: gdk::ModifierType,
        pressed: bool,
    ) -> glib::Propagation {
        let modifiers = modifiers(state);
        self.modifiers.set(modifiers);
        // Outside a text field, Space presses what has the keyboard.
        if key == gdk::Key::space && !modifiers.command && !self.context().text_edit_focused() {
            self.push(key_event(egui::Key::Space, pressed, modifiers));
            return glib::Propagation::Stop;
        }
        let Some(name) = key_name(key) else {
            return glib::Propagation::Proceed;
        };
        if modifiers.command {
            // The editing shortcuts are the field's; the rest are the window's.
            match name {
                egui::Key::C if pressed => self.push(Event::Copy),
                egui::Key::X if pressed => self.push(Event::Cut),
                egui::Key::V if pressed => self.paste(),
                egui::Key::C | egui::Key::X | egui::Key::V => {}
                egui::Key::A
                | egui::Key::Z
                | egui::Key::Y
                | egui::Key::Backspace
                | egui::Key::Delete
                | egui::Key::ArrowLeft
                | egui::Key::ArrowRight
                | egui::Key::Home
                | egui::Key::End => self.push(key_event(name, pressed, modifiers)),
                _ => return glib::Propagation::Proceed,
            }
            return glib::Propagation::Stop;
        }
        if modifiers.alt || is_typed(name) {
            // Letters arrive as text from the input method; Alt belongs to the window.
            return glib::Propagation::Proceed;
        }
        self.push(key_event(name, pressed, modifiers));
        glib::Propagation::Stop
    }

    fn paste(self: &Rc<Self>) {
        let clipboard = self.area.clipboard();
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Ok(Some(text)) = clipboard.read_text_future().await {
                if let Some(s) = this.upgrade() {
                    s.push(Event::Paste(text.to_string()));
                }
            }
        });
    }
}

fn context(fonts: &egui::FontDefinitions) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_fonts(fonts.clone());
    ctx.add_font_provider(Arc::new(
        egui_system_font_provider::SystemFontProvider::new(),
    ));
    // The page has its own zoom; the interface does not take Ctrl+plus for itself.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx
}

fn key_event(key: egui::Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

fn modifiers(state: gdk::ModifierType) -> Modifiers {
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    Modifiers {
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        ctrl,
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        mac_cmd: false,
        command: ctrl,
    }
}

/// Whether a key without Ctrl writes something, which the input method takes care of.
fn is_typed(key: egui::Key) -> bool {
    use egui::Key;
    !matches!(
        key,
        Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::Escape
            | Key::Tab
            | Key::Backspace
            | Key::Enter
            | Key::Delete
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
    )
}

fn key_name(key: gdk::Key) -> Option<egui::Key> {
    use egui::Key;
    Some(match key {
        gdk::Key::Down | gdk::Key::KP_Down => Key::ArrowDown,
        gdk::Key::Left | gdk::Key::KP_Left => Key::ArrowLeft,
        gdk::Key::Right | gdk::Key::KP_Right => Key::ArrowRight,
        gdk::Key::Up | gdk::Key::KP_Up => Key::ArrowUp,
        gdk::Key::Escape => Key::Escape,
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab => Key::Tab,
        gdk::Key::BackSpace => Key::Backspace,
        gdk::Key::Return | gdk::Key::KP_Enter => Key::Enter,
        gdk::Key::Delete | gdk::Key::KP_Delete => Key::Delete,
        gdk::Key::Home | gdk::Key::KP_Home => Key::Home,
        gdk::Key::End | gdk::Key::KP_End => Key::End,
        gdk::Key::Page_Up => Key::PageUp,
        gdk::Key::Page_Down => Key::PageDown,
        other => {
            let c = other.to_unicode()?.to_ascii_uppercase();
            Key::from_name(c.to_string().as_str())?
        }
    })
}

fn cursor_name(cursor: egui::CursorIcon) -> &'static str {
    use egui::CursorIcon;
    match cursor {
        CursorIcon::PointingHand => "pointer",
        CursorIcon::Text => "text",
        CursorIcon::Grab => "grab",
        CursorIcon::Grabbing => "grabbing",
        CursorIcon::NotAllowed => "not-allowed",
        CursorIcon::ResizeHorizontal | CursorIcon::ResizeColumn => "col-resize",
        CursorIcon::ResizeVertical | CursorIcon::ResizeRow => "row-resize",
        CursorIcon::None => "none",
        _ => "default",
    }
}

/// The painter of the context that is current, which is the area's while it renders. GTK loads
/// OpenGL through libepoxy, so the functions are asked of it.
fn make_painter() -> Result<egui_glow::Painter, String> {
    thread_local! {
        static EPOXY: Option<libloading::Library> = {
            // SAFETY: libepoxy is the library GTK itself has loaded; loading it again runs
            // no initialiser of its own.
            unsafe { libloading::Library::new("libepoxy.so.0") }.ok()
        };
    }
    let gl = EPOXY.with(|library| {
        let library = library.as_ref().ok_or("falta libepoxy.so.0")?;
        // SAFETY: libepoxy exports each OpenGL function `f` as a variable `epoxy_f` that
        // holds its address, and the area's context is current while we are in `render`.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                library
                    .get::<*const *const c_void>(format!("epoxy_{name}\0").as_bytes())
                    .ok()
                    .map_or(std::ptr::null(), |variable| **variable)
            })
        };
        Ok::<_, &str>(gl)
    })?;
    egui_glow::Painter::new(Arc::new(gl), "", None, true).map_err(|e| e.to_string())
}

/// The GTK pictures a view has on the graphics card, by the address of the GTK one. The GTK
/// one is kept so its address cannot be taken by another while it is here.
#[derive(Default)]
pub struct Pictures {
    kept: HashMap<usize, (gdk::Texture, egui::TextureHandle)>,
    used: HashMap<usize, (gdk::Texture, egui::TextureHandle)>,
}

impl Pictures {
    /// The texture of `picture`, sent to the card the first time.
    pub fn get(&mut self, ctx: &egui::Context, picture: gdk::Texture) -> egui::TextureHandle {
        let key = picture.as_ptr() as usize;
        let handle = self
            .used
            .get(&key)
            .or_else(|| self.kept.get(&key))
            .map(|(_, h)| h.clone())
            .unwrap_or_else(|| upload(ctx, &picture));
        self.used.insert(key, (picture, handle.clone()));
        handle
    }

    /// Ends a frame: what nothing showed in it leaves the card.
    pub fn sweep(&mut self) {
        self.kept = std::mem::take(&mut self.used);
    }

    /// Forgets them all: the context they were sent to is gone.
    pub fn clear(&mut self) {
        self.kept.clear();
        self.used.clear();
    }
}

/// The pixels of `p` as GTK shows them.
pub fn texture_of(p: &Pixbuf) -> gdk::Texture {
    gdk::MemoryTexture::new(
        p.width(),
        p.height(),
        if p.has_alpha() {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        },
        &p.read_pixel_bytes(),
        p.rowstride() as usize,
    )
    .upcast()
}

/// A GTK picture as a texture of `ctx`.
pub fn upload(ctx: &egui::Context, texture: &gdk::Texture) -> egui::TextureHandle {
    ctx.load_texture(
        "favicon",
        color_image(texture),
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    )
}

/// The pixels of a GTK picture as Nodalia UI takes them.
pub fn color_image(texture: &gdk::Texture) -> egui::ColorImage {
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied);
    let (bytes, stride) = downloader.download_bytes();
    let (width, height) = (
        texture.width().max(0) as usize,
        texture.height().max(0) as usize,
    );
    let mut pixels = Vec::with_capacity(width * height * 4);
    for row in bytes.chunks(stride.max(1)).take(height) {
        pixels.extend_from_slice(row.get(..width * 4).unwrap_or_default());
    }
    pixels.resize(width * height * 4, 0);
    egui::ColorImage::from_rgba_premultiplied([width, height], &pixels)
}

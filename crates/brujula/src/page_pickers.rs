// SPDX-License-Identifier: GPL-3.0-or-later
//! What a page asks the person to choose: the list of a `<select>` and the colour of a colour
//! field, both drawn by Nodalia UI beside the field.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use brujula_nui::colors::{self, Picker, Rgb};
use brujula_nui::picklist::{self, Choice, Picklist};
use nodalia_gtk::gtk::{self, gdk, gio, glib, prelude::*};
use webkit6::prelude::*;
use webkit6::{ColorChooserRequest, OptionMenu, OptionMenuItem, WebView};

use crate::popup::{self, Popup};
use crate::{dialogs, memory, paths};

/// Has the lists and colour fields of `view` chosen in Brújula's own views.
pub fn connect(view: &WebView) {
    eyedropper::look_for();
    view.connect_show_option_menu(|view, menu, at| {
        list(view, menu, at);
        true
    });
    view.connect_run_color_chooser(|view, asked| {
        chooser(view, asked, &asked.element_rectangle());
        true
    });
}

/// Shows `popup` in `pop` beside the field at `at` of the page, and calls `closed` when it goes.
fn open(
    view: &WebView,
    at: &gdk::Rectangle,
    pop: &gtk::Popover,
    popup: Rc<Popup>,
    closed: impl Fn() + 'static,
) {
    pop.set_child(Some(&popup.surface.root));
    pop.set_parent(view);
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    pop.set_pointing_to(Some(at));
    pop.connect_map(move |_| popup.show());
    // The tab can be left, or closed, with it open.
    let shown = pop.downgrade();
    let left = view.connect_unmap(move |_| {
        if let Some(pop) = shown.upgrade() {
            pop.popdown();
        }
    });
    let left = Cell::new(Some(left));
    let view = view.clone();
    pop.connect_closed(move |pop| {
        if let Some(left) = left.take() {
            view.disconnect(left);
        }
        closed();
        if view.is_mapped() {
            view.grab_focus();
        }
        // Later: the page has to be there until the popover has left it.
        let (pop, view) = (pop.clone(), view.clone());
        glib::idle_add_local_once(move || {
            pop.unparent();
            drop(view);
        });
        glib::timeout_add_local_once(std::time::Duration::from_secs(2), memory::give_back);
    });
    pop.popup();
}

fn popdown(pop: &glib::WeakRef<gtk::Popover>) {
    if let Some(pop) = pop.upgrade() {
        pop.popdown();
    }
}

fn choice(mut item: OptionMenuItem) -> Choice {
    let text = |t: Option<glib::GString>| t.map(Into::into).unwrap_or_default();
    Choice {
        label: text(item.label()),
        hint: text(item.tooltip()),
        enabled: item.is_enabled(),
        group: item.is_group_label(),
        in_group: item.is_group_child(),
        selected: item.is_selected(),
    }
}

fn list(view: &WebView, menu: &OptionMenu, at: &gdk::Rectangle) {
    // A row WebKit does not give still takes its place: it is chosen by it.
    let choices = (0..menu.n_items())
        .map(|i| menu.item(i).map_or_else(Choice::default, choice))
        .collect();
    let model = Rc::new(RefCell::new(Picklist::new(choices, at.width() as f32)));
    let size = model.borrow().size();
    let tip = Rc::new(RefCell::new(None));
    let chosen = Rc::new(Cell::new(None));
    let pop = gtk::Popover::new();
    let (close, picked, said) = (pop.downgrade(), chosen.clone(), tip.clone());
    let popup = Popup::new(
        dialogs::look(),
        move |ui, look| model.borrow_mut().ui(ui, look, &mut said.borrow_mut()),
        move |outcome, _| {
            if let picklist::Outcome::Choose(at) = outcome {
                picked.set(u32::try_from(at).ok());
            }
            popdown(&close);
        },
    );
    popup.set_size(size);
    popup::hint(&popup.surface.area, &tip);
    // The page can take its list back.
    let shown = pop.downgrade();
    menu.connect_close(move |_| popdown(&shown));
    let menu = menu.clone();
    open(view, at, &pop, popup, move || {
        if let Some(at) = chosen.take() {
            menu.activate_item(at);
        }
        menu.close();
    });
}

fn rgb(color: gdk::RGBA) -> Rgb {
    [color.red(), color.green(), color.blue()].map(|part| (part * 255.0).round() as u8)
}

fn rgba([r, g, b]: Rgb) -> gdk::RGBA {
    let part = |p: u8| f32::from(p) / 255.0;
    gdk::RGBA::new(part(r), part(g), part(b), 1.0)
}

/// The colours kept from before.
fn recent() -> Vec<Rgb> {
    std::fs::read_to_string(paths::data_dir().join("colors"))
        .map(|kept| kept.lines().filter_map(colors::parse).collect())
        .unwrap_or_default()
}

fn remember(color: Rgb) {
    let mut kept = recent();
    colors::remember(&mut kept, color);
    let lines: String = kept.into_iter().map(|c| colors::hex(c) + "\n").collect();
    let dir = paths::data_dir();
    if let Err(e) =
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("colors"), lines))
    {
        eprintln!("brujula: no se guardó el color: {e}");
    }
}

fn chooser(view: &WebView, asked: &ColorChooserRequest, at: &gdk::Rectangle) {
    let before = rgb(asked.rgba());
    let private = view.network_session().is_some_and(|s| s.is_ephemeral());
    let model = Rc::new(RefCell::new(Picker::new(
        before,
        recent(),
        eyedropper::there(),
    )));
    let size = model.borrow().size();
    let pop = gtk::Popover::new();
    let cancelled = Rc::new(Cell::new(false));
    // While the screen has the pointer the popover may go; the field still waits.
    let picking = Rc::new(Cell::new(false));
    let end: Rc<dyn Fn()> = {
        let (asked, model, cancelled) = (asked.clone(), model.clone(), cancelled.clone());
        Rc::new(move || {
            if cancelled.get() {
                asked.cancel();
                return;
            }
            let color = model.borrow().color();
            if color != before {
                asked.set_rgba(&rgba(color));
                if !private {
                    remember(color);
                }
            }
            asked.finish();
        })
    };
    let drawn = model.clone();
    let popup = Popup::new(
        dialogs::look(),
        move |ui, look| drawn.borrow_mut().ui(ui, look),
        {
            let (asked, model, end) = (asked.clone(), model.clone(), end.clone());
            let (close, cancelled, picking) = (pop.downgrade(), cancelled.clone(), picking.clone());
            move |outcome, surface| match outcome {
                colors::Outcome::Color(color) => asked.set_rgba(&rgba(color)),
                colors::Outcome::Done => popdown(&close),
                colors::Outcome::Cancel => {
                    cancelled.set(true);
                    popdown(&close);
                }
                colors::Outcome::Edit(edit) => surface.edit(edit),
                colors::Outcome::FromScreen => {
                    picking.set(true);
                    let (asked, model, end) = (asked.clone(), model.clone(), end.clone());
                    let (close, picking) = (close.clone(), picking.clone());
                    let surface = surface.clone();
                    glib::spawn_future_local(async move {
                        let color = eyedropper::pick().await;
                        picking.set(false);
                        if let Some(color) = color {
                            model.borrow_mut().set(color);
                            asked.set_rgba(&rgba(color));
                        }
                        if close.upgrade().is_some_and(|pop| pop.is_mapped()) {
                            surface.redraw();
                        } else {
                            end();
                        }
                    });
                }
            }
        },
    );
    popup.set_size(size);
    let shown = pop.downgrade();
    asked.connect_finished(move |_| popdown(&shown));
    open(view, at, &pop, popup, move || {
        if !picking.get() {
            end();
        }
    });
}

/// Picking a colour from anywhere on the screen, through the desktop's portal.
mod eyedropper {
    use super::*;

    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";

    thread_local! {
        static THERE: Cell<bool> = const { Cell::new(false) };
        static ASKED: Cell<bool> = const { Cell::new(false) };
    }

    pub fn there() -> bool {
        THERE.get()
    }

    /// Asks the desktop, once, whether it can pick colours.
    pub fn look_for() {
        if ASKED.replace(true) {
            return;
        }
        glib::spawn_future_local(async {
            let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
                return;
            };
            let asked = bus
                .call_future(
                    Some(PORTAL),
                    PATH,
                    "org.freedesktop.DBus.Properties",
                    "Get",
                    Some(&(SCREENSHOT, "version").to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    2000,
                )
                .await;
            // The second version is the first that picks colours.
            THERE.set(asked.is_ok_and(|reply| {
                reply
                    .child_value(0)
                    .as_variant()
                    .and_then(|version| version.get::<u32>())
                    .is_some_and(|version| version >= 2)
            }));
        });
    }

    /// The colour in the portal's answer, unless it was given up.
    pub fn answered(reply: &glib::Variant) -> Option<Rgb> {
        // Anything else would not be read but end Brújula.
        if reply.type_().as_str() != "(ua{sv})" || reply.child_value(0).get::<u32>() != Some(0) {
            return None;
        }
        let results = glib::VariantDict::new(Some(&reply.child_value(1)));
        let (r, g, b) = results.lookup::<(f64, f64, f64)>("color").ok().flatten()?;
        Some([r, g, b].map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8))
    }

    pub async fn pick() -> Option<Rgb> {
        let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
        let token = format!("brujula{}", glib::random_int());
        let name = bus.unique_name()?;
        let name = name.trim_start_matches(':').replace('.', "_");
        let handle = format!("{PATH}/request/{name}/{token}");
        let (send, answer) = futures_channel::oneshot::channel();
        let send = RefCell::new(Some(send));
        // Listening before asking: the answer can come at once.
        let _heard = bus.subscribe_to_signal(
            Some(PORTAL),
            Some("org.freedesktop.portal.Request"),
            Some("Response"),
            Some(&handle),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                if let Some(send) = send.take() {
                    let _ = send.send(answered(signal.parameters));
                }
            },
        );
        let options = glib::VariantDict::new(None);
        options.insert("handle_token", &token);
        let asked = bus
            .call_future(
                Some(PORTAL),
                PATH,
                SCREENSHOT,
                "PickColor",
                Some(&glib::Variant::tuple_from_iter([
                    "".to_variant(),
                    options.end(),
                ])),
                None,
                gio::DBusCallFlags::NONE,
                -1,
            )
            .await;
        if let Err(e) = asked {
            eprintln!("brujula: el portal no dio un color: {e}");
            return None;
        }
        answer.await.ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::eyedropper::answered;
    use super::*;

    fn reply(code: u32, color: Option<(f64, f64, f64)>) -> glib::Variant {
        let results = glib::VariantDict::new(None);
        if let Some(color) = color {
            results.insert("color", color);
        }
        glib::Variant::tuple_from_iter([code.to_variant(), results.end()])
    }

    #[test]
    fn the_colour_of_the_screen_is_read_from_the_portals_answer() {
        assert_eq!(
            answered(&reply(0, Some((1.0, 0.5, 0.0)))),
            Some([255, 128, 0])
        );
        assert_eq!(
            answered(&reply(0, Some((2.0, -1.0, 0.0)))),
            Some([255, 0, 0])
        );
    }

    #[test]
    fn a_colour_given_up_or_missing_is_none() {
        assert_eq!(answered(&reply(1, Some((1.0, 1.0, 1.0)))), None);
        assert_eq!(answered(&reply(0, None)), None);
        assert_eq!(answered(&"nada".to_variant()), None);
    }
}

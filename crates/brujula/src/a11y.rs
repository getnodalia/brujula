// SPDX-License-Identifier: GPL-3.0-or-later
//! What Nodalia UI draws, said to screen readers. They read GTK widgets and see only an empty
//! drawing area, so while one is on, each thing in the view's accessibility tree has an invisible
//! widget where it is drawn, and pressing that widget presses the thing.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use egui::accesskit::{Node, NodeId, Role, Toggled, TreeUpdate};
use nodalia_gtk::gtk::{self, gio, glib, prelude::*};

const BUS: &str = "org.a11y.Bus";
const PATH: &str = "/org/a11y/bus";
const STATUS: &str = "org.a11y.Status";

thread_local! {
    static READING: Cell<bool> = const { Cell::new(false) };
    static WATCHED: RefCell<Option<gio::DBusProxy>> = const { RefCell::new(None) };
}

/// Whether a screen reader is on. The desktop says so, and says when that changes.
pub fn screen_reader() -> bool {
    WATCHED.with(|watched| {
        if watched.borrow().is_none() {
            let proxy = gio::DBusProxy::for_bus_sync(
                gio::BusType::Session,
                gio::DBusProxyFlags::DO_NOT_AUTO_START,
                None,
                BUS,
                PATH,
                STATUS,
                gio::Cancellable::NONE,
            );
            if let Ok(proxy) = proxy {
                READING.set(says_reading(&proxy));
                proxy.connect_local("g-properties-changed", false, |args| {
                    if let Some(Ok(proxy)) = args.first().map(|v| v.get::<gio::DBusProxy>()) {
                        READING.set(says_reading(&proxy));
                    }
                    None
                });
                *watched.borrow_mut() = Some(proxy);
            }
        }
    });
    READING.get()
}

fn says_reading(proxy: &gio::DBusProxy) -> bool {
    proxy
        .cached_property("ScreenReaderEnabled")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false)
}

/// One thing to say, in reading order.
#[derive(Clone, PartialEq)]
struct Item {
    id: NodeId,
    pressable: bool,
    option: bool,
    field: bool,
    name: String,
    selected: Option<bool>,
    /// A button that stays in: whether it is.
    pressed: Option<bool>,
    enabled: bool,
    /// Left, top, width and height.
    at: (i32, i32, i32, i32),
}

/// The widgets over one area.
pub struct Mirror {
    /// Goes over the area in an overlay. It takes neither the pointer nor the keyboard.
    pub layer: gtk::Fixed,
    widgets: RefCell<HashMap<NodeId, gtk::Widget>>,
    said: RefCell<Vec<Item>>,
    focus: Cell<Option<NodeId>>,
    /// The row the arrows are on while the keyboard is in a field above a list.
    chosen: Cell<Option<NodeId>>,
    press: Rc<dyn Fn(NodeId)>,
}

impl Mirror {
    /// `press` is told which thing the screen reader pressed.
    pub fn new(press: impl Fn(NodeId) + 'static) -> Self {
        let layer = gtk::Fixed::new();
        layer.set_opacity(0.0);
        layer.set_can_target(false);
        layer.set_can_focus(false);
        layer.set_overflow(gtk::Overflow::Hidden);
        Self {
            layer,
            widgets: RefCell::new(HashMap::new()),
            said: RefCell::new(Vec::new()),
            focus: Cell::new(None),
            chosen: Cell::new(None),
            press: Rc::new(press),
        }
    }

    /// Takes the tree of the last frame. While `area` has the keyboard, what the focus moves to
    /// is said aloud, and so is the row the arrows choose under a text field.
    pub fn show(&self, tree: &TreeUpdate, area: &gtk::GLArea) {
        let items = items(tree);
        if *self.said.borrow() != items {
            self.build(&items);
            *self.said.borrow_mut() = items;
        }
        let said = self.said.borrow();
        let focused = said.iter().find(|i| i.id == tree.focus);
        let chosen = focused
            .filter(|i| i.field)
            .and_then(|_| said.iter().find(|i| i.selected == Some(true)));
        let moved = self.focus.replace(Some(tree.focus)) != Some(tree.focus);
        let other = self.chosen.replace(chosen.map(|i| i.id)) != chosen.map(|i| i.id);
        let aloud = if moved {
            focused
        } else {
            chosen.filter(|_| other)
        };
        if let Some(item) = aloud.filter(|_| area.has_focus()) {
            area.announce(&item.name, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn build(&self, items: &[Item]) {
        let mut widgets = self.widgets.borrow_mut();
        let mut kept = HashMap::with_capacity(items.len());
        let mut last: Option<gtk::Widget> = None;
        for item in items {
            let widget = widgets
                .remove(&item.id)
                .filter(|w| w.is::<gtk::Button>() == item.pressable)
                .unwrap_or_else(|| self.widget(item));
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                button.update_property(&[gtk::accessible::Property::Label(&item.name)]);
                if let Some(selected) = item.selected {
                    button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
                }
                if let Some(pressed) = item.pressed {
                    let state = if pressed {
                        gtk::AccessibleTristate::True
                    } else {
                        gtk::AccessibleTristate::False
                    };
                    button.update_state(&[gtk::accessible::State::Pressed(state)]);
                }
                button.set_sensitive(item.enabled);
            } else if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                label.set_label(&item.name);
            }
            let (x, y, width, height) = item.at;
            widget.set_size_request(width, height);
            if widget.parent().is_none() {
                self.layer.put(&widget, f64::from(x), f64::from(y));
            } else {
                self.layer.move_(&widget, f64::from(x), f64::from(y));
            }
            // The order of the children is the order they are read in.
            match &last {
                Some(last) => widget.insert_after(&self.layer, Some(last)),
                None => widget.insert_after(&self.layer, None::<&gtk::Widget>),
            }
            last = Some(widget.clone());
            kept.insert(item.id, widget);
        }
        for (_, gone) in widgets.drain() {
            self.layer.remove(&gone);
        }
        *widgets = kept;
    }

    fn widget(&self, item: &Item) -> gtk::Widget {
        if !item.pressable {
            let label = gtk::Label::new(None);
            label.set_overflow(gtk::Overflow::Hidden);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.add_css_class("brujula-spoken");
            return label.upcast();
        }
        let role = if item.option {
            gtk::AccessibleRole::ListItem
        } else {
            gtk::AccessibleRole::Button
        };
        let button = gtk::Button::builder()
            .accessible_role(role)
            .focusable(false)
            .can_target(false)
            .css_classes(["brujula-spoken"])
            .build();
        let press = self.press.clone();
        let id = item.id;
        button.connect_clicked(move |_| {
            // After the click: what it does may rebuild these widgets.
            let press = press.clone();
            glib::idle_add_local_once(move || press(id));
        });
        button.upcast()
    }
}

/// The things with something to say, as a reader goes through the tree.
fn items(tree: &TreeUpdate) -> Vec<Item> {
    let nodes: HashMap<NodeId, &Node> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let mut out = Vec::new();
    let Some(root) = tree.tree.as_ref().map(|t| t.root) else {
        return out;
    };
    let mut next = vec![root];
    while let Some(id) = next.pop() {
        let Some(node) = nodes.get(&id) else { continue };
        if node.is_hidden() {
            continue;
        }
        next.extend(node.children().iter().rev());
        // The pieces of a text are the text already said.
        if node.role() == Role::TextRun {
            continue;
        }
        if let Some(item) = item(id, node) {
            out.push(item);
        }
    }
    out
}

fn item(id: NodeId, node: &Node) -> Option<Item> {
    let role = node.role();
    let field = matches!(
        role,
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput
    );
    let name = match (node.label(), node.value()) {
        (Some(label), Some(value)) if field => format!("{label}: {value}"),
        (label, value) => label.or(value)?.to_owned(),
    };
    let bounds = node.bounds()?;
    if name.is_empty() {
        return None;
    }
    let pressable = matches!(
        role,
        Role::Button | Role::ListBoxOption | Role::Link | Role::CheckBox | Role::RadioButton
    );
    Some(Item {
        id,
        pressable,
        option: role == Role::ListBoxOption,
        field,
        name,
        // egui says a row is the chosen one by calling it toggled.
        selected: (role == Role::ListBoxOption).then(|| node.toggled() == Some(Toggled::True)),
        pressed: node
            .toggled()
            .filter(|_| matches!(role, Role::Button | Role::CheckBox))
            .map(|t| t == Toggled::True),
        enabled: !node.is_disabled(),
        at: (
            bounds.x0 as i32,
            bounds.y0 as i32,
            bounds.width().max(1.0) as i32,
            bounds.height().max(1.0) as i32,
        ),
    })
}

#[cfg(test)]
mod tests {
    use egui::accesskit::{Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};

    use super::items;

    fn node(role: Role, name: &str) -> Node {
        let mut node = Node::new(role);
        if !name.is_empty() {
            node.set_label(name);
        }
        node.set_bounds(Rect {
            x0: 1.0,
            y0: 2.0,
            x1: 11.0,
            y1: 22.0,
        });
        node
    }

    #[test]
    fn the_tree_is_read_in_order_with_what_each_thing_is() {
        let mut root = node(Role::Window, "");
        root.set_children(vec![NodeId(1), NodeId(3)]);
        let mut field = node(Role::TextInput, "Buscar");
        field.set_value("sie");
        field.set_children(vec![NodeId(2)]);
        let run = node(Role::TextRun, "sie");
        let mut row = node(Role::ListBoxOption, "Sierra");
        row.set_toggled(Toggled::True);
        let update = TreeUpdate {
            nodes: vec![
                (NodeId(0), root),
                (NodeId(3), row),
                (NodeId(1), field),
                (NodeId(2), run),
            ],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        };
        let read = items(&update);
        assert_eq!(
            read.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["Buscar: sie", "Sierra"]
        );
        assert!(read[0].field && !read[0].pressable);
        assert!(read[1].pressable && read[1].option);
        assert_eq!(read[1].selected, Some(true));
        assert_eq!(read[1].at, (1, 2, 10, 20));
    }

    #[test]
    fn a_password_field_is_read_as_a_field() {
        let mut root = node(Role::Window, "");
        root.set_children(vec![NodeId(1)]);
        let mut field = node(Role::PasswordInput, "Contraseña");
        field.set_value("••••");
        let read = items(&TreeUpdate {
            nodes: vec![(NodeId(0), root), (NodeId(1), field)],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        });
        assert_eq!(read[0].name, "Contraseña: ••••");
        assert!(read[0].field && !read[0].pressable);
    }

    #[test]
    fn a_tick_says_whether_it_is_on() {
        let mut root = node(Role::Window, "");
        root.set_children(vec![NodeId(1)]);
        let mut tick = node(Role::CheckBox, "Barra lateral");
        tick.set_toggled(Toggled::True);
        let read = items(&TreeUpdate {
            nodes: vec![(NodeId(0), root), (NodeId(1), tick)],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        });
        assert!(read[0].pressable);
        assert_eq!(read[0].pressed, Some(true));
    }
}

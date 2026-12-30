// SPDX-License-Identifier: GPL-3.0-or-later
//! The menu of a page, drawn like the browser's other menus.
//!
//! WebKit only wires what its entries do while it puts up its own menu, so it is left to make
//! it: its popover is not let be seen, and what it lists is read from it and shown in ours.

use std::collections::HashMap;

use super::menus::Menu;
use super::*;

/// What WebKit calls the group of actions of its menu.
const GROUP: &str = "webkitContextMenu.";

/// What each entry does, by the name of its action.
type Actions = HashMap<String, gio::Action>;

/// The actions of `items`, those of their submenus too.
fn actions(items: Vec<webkit6::ContextMenuItem>, into: &mut Actions) {
    for item in items {
        if let Some(action) = item.gaction() {
            into.insert(action.name().into(), action);
        }
        if let Some(submenu) = item.submenu() {
            actions(submenu.items(), into);
        }
    }
}

/// A label without the mark of its mnemonic.
fn plain(label: &str) -> String {
    label
        .split("__")
        .map(|part| part.replace('_', ""))
        .collect::<Vec<_>>()
        .join("_")
}

/// Puts into `menu` what `model` lists, with a line between its groups. `false` if something in
/// it cannot be done from here.
fn fill(menu: &mut Menu, model: &gio::MenuModel, actions: &Actions) -> bool {
    let text = |at: i32, attribute: &str| {
        model
            .item_attribute_value(at, attribute, None)
            .and_then(|value| value.get::<String>())
    };
    let mut whole = true;
    for i in 0..model.n_items() {
        if let Some(section) = model.item_link(i, gio::MENU_LINK_SECTION) {
            menu.group(|menu| whole &= fill(menu, &section, actions));
            continue;
        }
        let label = plain(&text(i, gio::MENU_ATTRIBUTE_LABEL).unwrap_or_default());
        if let Some(submenu) = model.item_link(i, gio::MENU_LINK_SUBMENU) {
            menu.submenu(&label, |menu| whole &= fill(menu, &submenu, actions));
            continue;
        }
        let action = text(i, gio::MENU_ATTRIBUTE_ACTION)
            .as_deref()
            .and_then(|name| name.strip_prefix(GROUP))
            .and_then(|name| actions.get(name))
            .cloned();
        let Some(action) = action else {
            whole = false;
            continue;
        };
        let target = model.item_attribute_value(i, gio::MENU_ATTRIBUTE_TARGET, None);
        let ticked = action.state().and_then(|state| state.get::<bool>());
        menu.choice(
            &label,
            action.is_enabled(),
            ticked,
            Box::new(move |_| action.activate(target.as_ref())),
        );
    }
    whole
}

/// The popover WebKit has ready for the menu of `view`.
fn webkits_popover(view: &WebView) -> Option<gtk::PopoverMenu> {
    let mut child = view.last_child();
    while let Some(widget) = child {
        child = widget.prev_sibling();
        if let Ok(popover) = widget.downcast::<gtk::PopoverMenu>() {
            return Some(popover);
        }
    }
    None
}

impl Browser {
    /// Shows our menu in place of the one WebKit is about to put up over `view`. Theirs stays if
    /// ours could not do all it does.
    pub(super) fn draw_page_menu(self: &Rc<Self>, view: &WebView, menu: &webkit6::ContextMenu) {
        let Some(theirs) = webkits_popover(view) else {
            return;
        };
        let mut found = Actions::new();
        actions(menu.items(), &mut found);
        // It is put up as soon as this returns: not to be seen meanwhile.
        theirs.set_opacity(0.0);
        let this = Rc::downgrade(self);
        let view = view.downgrade();
        glib::idle_add_local_once(move || {
            let (Some(browser), Some(view)) = (this.upgrade(), view.upgrade()) else {
                return;
            };
            let (pointed, at) = theirs.pointing_to();
            let mut ours = Menu::default();
            let whole = theirs
                .menu_model()
                .is_some_and(|model| fill(&mut ours, &model, &found));
            if !(theirs.is_visible() && pointed && whole) || ours.is_empty() {
                theirs.set_opacity(1.0);
                return;
            }
            theirs.popdown();
            let at = egui::pos2(at.x() as f32, at.y() as f32);
            // At the pointer by its corner, as WebKit's was.
            browser.open_menu_from(ours, &view, at, gtk::Align::Start);
        });
    }
}

#[cfg(test)]
mod tests {
    use brujula_nui::menu::Entry;

    use super::*;

    /// A menu laid out as WebKit lays out its own: rows, then a section for each group.
    fn theirs() -> gio::Menu {
        let item = |label: &str, action: &str| {
            gio::MenuItem::new(Some(label), Some(&format!("{GROUP}{action}")))
        };
        let top = gio::Menu::new();
        top.append_item(&item("_Back", "back"));
        top.append_section(None, &gio::Menu::new());
        let group = gio::Menu::new();
        group.append_item(&item("Show _Controls", "controls"));
        let font = gio::Menu::new();
        font.append_item(&item("snake__case", "bold"));
        group.append_submenu(Some("_Font"), &font);
        top.append_section(None, &group);
        top
    }

    fn all(names: &[&str]) -> Actions {
        names
            .iter()
            .map(|name| {
                let action = if *name == "controls" {
                    gio::SimpleAction::new_stateful(name, None, &true.to_variant())
                } else {
                    gio::SimpleAction::new(name, None)
                };
                action.set_enabled(*name != "back");
                (name.to_string(), action.upcast())
            })
            .collect()
    }

    #[test]
    fn what_webkit_lists_is_kept_as_it_was() {
        let mut menu = Menu::default();
        assert!(fill(
            &mut menu,
            theirs().upcast_ref(),
            &all(&["back", "controls", "bold"])
        ));
        // The empty group leaves no line of its own.
        let [Entry::Item(back), Entry::Rule, Entry::Item(controls), Entry::Submenu { label, entries }] =
            menu.entries()
        else {
            panic!("{:?}", menu.entries());
        };
        assert_eq!((back.label.as_str(), back.enabled), ("Back", false));
        assert_eq!(
            (controls.label.as_str(), controls.checked),
            ("Show Controls", Some(true))
        );
        assert_eq!(label, "Font");
        assert!(matches!(entries.as_slice(), [Entry::Item(i)] if i.label == "snake_case"));
    }

    #[test]
    fn an_entry_that_cannot_be_done_is_told_apart() {
        let mut menu = Menu::default();
        assert!(!fill(
            &mut menu,
            theirs().upcast_ref(),
            &all(&["back", "controls"])
        ));
    }
}

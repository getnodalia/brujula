//! Reordering the tabs by dragging them: the dragged tab goes before or after the one it is
//! dropped on, and takes that tab's folder. The dragging itself is the sidebar view's.

use super::*;

/// Where in the model the dragged tab at `from` ends up when dropped on the tab at `target`:
/// `to` is an index in the list as it is once the dragged tab has been taken out and put back.
fn landing(from: usize, target: usize, after: bool) -> usize {
    match (from < target, after) {
        (true, true) => target,
        (true, false) => target - 1,
        (false, true) => target + 1,
        (false, false) => target,
    }
}

impl Browser {
    /// Puts `dragged` before or after `target`, in `target`'s folder.
    pub(super) fn drop_tab(self: &Rc<Self>, dragged: TabId, target: TabId, after: bool) {
        if dragged == target {
            return;
        }
        let (positions, folder) = {
            let m = self.model.borrow();
            let (Some(from), Some(to), Some(t), Some(d)) = (
                m.position(dragged),
                m.position(target),
                m.get(target),
                m.get(dragged),
            ) else {
                return;
            };
            // Only inside a space: the rows of the others are not on the list.
            if t.space != d.space {
                return;
            }
            let folder = self
                .folders
                .borrow()
                .folder_of(t.folder, t.space, &t.url, &t.title);
            ((from, to), folder)
        };
        let changes = self
            .model
            .borrow_mut()
            .move_to(dragged, landing(positions.0, positions.1, after));
        self.apply(changes);
        let mine = {
            let m = self.model.borrow();
            m.get(dragged).and_then(|t| {
                self.folders
                    .borrow()
                    .folder_of(t.folder, t.space, &t.url, &t.title)
            })
        };
        if mine != folder {
            self.put_tab_in_folder(dragged, Some(folder.unwrap_or(NO_FOLDER)));
        }
        self.side_list.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_lands_next_to_the_tab_it_is_on() {
        // Tabs 0 1 2 3: drag 0 below 2 -> it ends at index 2; above 2 -> index 1.
        assert_eq!(landing(0, 2, true), 2);
        assert_eq!(landing(0, 2, false), 1);
        // Drag 3 above 1 -> index 1; below 1 -> index 2.
        assert_eq!(landing(3, 1, false), 1);
        assert_eq!(landing(3, 1, true), 2);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use egui::Key;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::*;

fn harness(model: Model) -> (Harness<'static>, Rc<RefCell<Vec<Outcome>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shown = seen.clone();
    let look = Look::new(false, "#0c9a58", false);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let h = Harness::builder()
        .with_size(size(&model))
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            if let Some(outcome) = ui(view, &look, &model) {
                shown.borrow_mut().push(outcome);
            }
        });
    (h, seen)
}

fn row(id: u64, name: &str, running: bool, done: bool) -> Row {
    Row {
        id,
        name: name.to_owned(),
        status: "estado".to_owned(),
        running,
        fraction: running.then_some(0.5),
        done,
    }
}

#[test]
fn each_download_offers_what_can_be_done_with_it() {
    let (mut h, seen) = harness(Model {
        rows: vec![
            row(3, "uno.zip", true, false),
            row(2, "dos.pdf", false, true),
            row(1, "tres.sh", false, false),
        ],
        every_row: false,
    });
    h.run_steps(3);
    for name in [
        "Cancelar la descarga: uno.zip",
        "Abrir: dos.pdf",
        "Mostrar en la carpeta: dos.pdf",
        "Limpiar",
    ] {
        h.get_by_label(name).click();
        h.run_steps(2);
    }
    assert!(h.query_by_label("Abrir: tres.sh").is_none());
    assert!(h.query_by_label("Cancelar la descarga: dos.pdf").is_none());
    assert_eq!(
        *seen.borrow(),
        vec![
            Outcome::Cancel(3),
            Outcome::Open(2),
            Outcome::Folder(2),
            Outcome::Clear
        ]
    );
}

#[test]
fn with_nothing_it_says_so_and_escape_closes() {
    let (mut h, seen) = harness(Model::default());
    h.run_steps(3);
    assert!(h.query_by_label(NONE).is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(*seen.borrow(), vec![Outcome::Close]);
}

#[test]
fn the_popover_grows_with_the_list_up_to_a_point() {
    let list = |n| Model {
        rows: (0..n).map(|i| row(i, "a", false, true)).collect(),
        every_row: false,
    };
    assert!(size(&list(2)).y > size(&list(1)).y);
    assert_eq!(size(&list(30)).y, size(&list(100)).y);
    assert_eq!(size(&list(30)).y, HEAD + TALLEST + 8.0);
}

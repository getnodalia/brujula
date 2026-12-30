//! Nodalia Arco, the typeface of Brújula (SIL Open Font License 1.1, from `nodalia-arco`).
//!
//! The toolkit reads fonts from the disk, so the files are written once to the cache and added to
//! this app's font map; nothing is installed for the user. A web page cannot see fonts registered
//! with Pango: the browser's own pages get it from `brujula-font://arco`.

use nodalia_gtk::gtk::gio;
use nodalia_gtk::gtk::glib;
use nodalia_gtk::gtk::{self, prelude::*};
use webkit6::{
    URISchemeRequest, UserContentInjectedFrames, UserContentManager, UserStyleLevel, UserStyleSheet,
};

pub const SCHEME: &str = "brujula-font";

/// Each face with the name it is served under.
fn faces() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    brujula_core::fonts::FACE_NAMES
        .into_iter()
        .zip(nodalia_arco::UI)
}

/// Makes Nodalia Arco known to the toolkit. Without it the text falls back to Inter.
pub fn install() {
    // Every widget draws with the same font map; a label nobody sees reaches it.
    let Some(map) = gtk::Label::new(None).pango_context().font_map() else {
        return;
    };
    // The version is in the folder, so a new one is written beside the old one.
    let dir = crate::paths::cache_dir().join("fonts").join("arco-1.250");
    for (name, face) in faces() {
        let path = dir.join(format!("{name}.ttf"));
        let known = std::fs::metadata(&path).is_ok_and(|m| m.len() == face.len() as u64);
        if !known {
            let written = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, face));
            if let Err(e) = written {
                eprintln!("brujula: no se pudo guardar la tipografía: {e}");
                return;
            }
        }
        if let Err(e) = map.add_font_file(&path) {
            eprintln!("brujula: no se pudo usar la tipografía: {e}");
        }
    }
}

/// Keeps the emoji font off the spaces and digits of the pages; see `brujula_core::fonts`.
pub fn mend_emoji(ucm: &UserContentManager) {
    ucm.add_style_sheet(&UserStyleSheet::new(
        &brujula_core::fonts::emoji_sheet(),
        UserContentInjectedFrames::AllFrames,
        UserStyleLevel::User,
        &[],
        &[],
    ));
}

pub fn serve(req: &URISchemeRequest) {
    let uri = req.uri().map(|u| u.to_string()).unwrap_or_default();
    let name = uri
        .strip_prefix("brujula-font://")
        .map(|n| n.trim_end_matches('/'));
    let Some((_, face)) = faces().find(|(n, _)| Some(*n) == name) else {
        req.finish_error(&mut glib::Error::new(
            gio::IOErrorEnum::NotFound,
            "unknown font",
        ));
        return;
    };
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(face));
    let response = webkit6::URISchemeResponse::new(&stream, -1);
    response.set_content_type("font/ttf");
    let headers = webkit6::soup::MessageHeaders::new(webkit6::soup::MessageHeadersType::Response);
    headers.append("Access-Control-Allow-Origin", "*");
    response.set_http_headers(headers);
    req.finish_with_response(&response);
}

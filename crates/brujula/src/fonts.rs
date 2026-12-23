//! Figtree, the typeface of Brújula (SIL Open Font License 1.1, in `resources/fonts/figtree`).
//!
//! The toolkit reads fonts from the disk, so the file is written once to the cache and added to
//! this app's font map; nothing is installed for the user. A web page cannot see fonts registered
//! with Pango: the browser's own pages get it from `brujula-font://figtree`.

use nodalia_gtk::gtk::gio;
use nodalia_gtk::gtk::glib;
use nodalia_gtk::gtk::{self, prelude::*};
use webkit6::{
    URISchemeRequest, UserContentInjectedFrames, UserContentManager, UserStyleLevel, UserStyleSheet,
};

pub const SCHEME: &str = "brujula-font";

const FIGTREE: &[u8] = include_bytes!("../resources/fonts/figtree/Figtree[wght].ttf");

/// Makes Figtree known to the toolkit. Without it the text falls back to Inter.
pub fn install() {
    let path = crate::paths::cache_dir()
        .join("fonts")
        .join("Figtree[wght].ttf");
    let known = std::fs::metadata(&path).is_ok_and(|m| m.len() == FIGTREE.len() as u64);
    if !known {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, FIGTREE));
        if let Err(e) = written {
            eprintln!("brujula: no se pudo guardar la tipografía: {e}");
            return;
        }
    }
    // Every widget draws with the same font map; a label nobody sees reaches it.
    if let Some(map) = gtk::Label::new(None).pango_context().font_map() {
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
    if uri
        .strip_prefix("brujula-font://")
        .map(|n| n.trim_end_matches('/'))
        != Some("figtree")
    {
        req.finish_error(&mut glib::Error::new(
            gio::IOErrorEnum::NotFound,
            "unknown font",
        ));
        return;
    }
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(FIGTREE));
    let response = webkit6::URISchemeResponse::new(&stream, -1);
    response.set_content_type("font/ttf");
    let headers = webkit6::soup::MessageHeaders::new(webkit6::soup::MessageHeadersType::Response);
    headers.append("Access-Control-Allow-Origin", "*");
    response.set_http_headers(headers);
    req.finish_with_response(&response);
}

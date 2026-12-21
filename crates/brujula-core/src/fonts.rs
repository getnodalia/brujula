//! The typeface of the browser's own pages: Figtree, for the text and the titles, as in the
//! window. The browser serves the file at `brujula-font://`; where it cannot be loaded the
//! system's own typeface stands in.

/// The CSS that declares the typeface. It goes first in a page's style sheet.
pub const FACES: &str = "@font-face{font-family:Figtree;font-weight:300 900;src:url(brujula-font://figtree) format('truetype')}\
body{font-family:Figtree,Inter,\"Adwaita Sans\",system-ui,sans-serif}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_name_the_face_and_have_a_fallback() {
        assert!(FACES.contains("brujula-font://figtree"));
        assert!(FACES.contains("system-ui"));
    }
}

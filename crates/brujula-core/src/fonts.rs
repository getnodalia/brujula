//! The typeface of the browser's own pages: Nodalia Arco, for the text and the titles, as in the
//! window. The browser serves the file at `brujula-font://`; where it cannot be loaded the
//! system's own typeface stands in.

/// The names the faces are served under, from the regular weight to the bold one.
pub const FACE_NAMES: [&str; 4] = ["arco", "arco-medium", "arco-semibold", "arco-bold"];

/// The CSS that declares the typeface. It goes first in a page's style sheet.
pub const FACES: &str = "@font-face{font-family:\"Nodalia Arco\";font-weight:400;src:url(brujula-font://arco) format('truetype')}\
@font-face{font-family:\"Nodalia Arco\";font-weight:500;src:url(brujula-font://arco-medium) format('truetype')}\
@font-face{font-family:\"Nodalia Arco\";font-weight:600;src:url(brujula-font://arco-semibold) format('truetype')}\
@font-face{font-family:\"Nodalia Arco\";font-weight:700;src:url(brujula-font://arco-bold) format('truetype')}\
body{font-family:\"Nodalia Arco\",Inter,\"Adwaita Sans\",system-ui,sans-serif}";

/// The names sites give to a colour emoji font. Fontconfig hands the system's own emoji font for
/// most of them.
const EMOJI_NAMES: [&str; 6] = [
    "Apple Color Emoji",
    "Segoe UI Emoji",
    "Noto Color Emoji",
    "Android Emoji",
    "EmojiOne Color",
    "Twemoji Mozilla",
];

/// The style sheet every page gets so an emoji font draws only emoji.
///
/// Such a font also has a space and the digits, for keycaps: the space is as wide as an emoji and
/// the digits are dark grey. A site that names it before its text font (Apple's do) gets wide gaps
/// between the words and digits that cannot be read on black. Emoji without a face here still
/// come from the system, as the last resort of the engine.
pub fn emoji_sheet() -> String {
    EMOJI_NAMES
        .iter()
        .map(|name| {
            format!(
                "@font-face{{font-family:\"{name}\";src:local(\"Noto Color Emoji\"),local(\"Twemoji\"),local(\"JoyPixels\");\
unicode-range:U+200D,U+20E3,U+231A-231B,U+23E9-23F3,U+23F8-23FA,U+25FD-25FE,U+2600-27BF,U+2B1B-2B1C,U+2B50,U+2B55,U+FE0F,U+1F000-1FAFF,U+E0020-E007F}}"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_name_the_face_and_have_a_fallback() {
        for name in FACE_NAMES {
            assert!(
                FACES.contains(&format!("(brujula-font://{name})")),
                "{name}"
            );
        }
        assert!(FACES.contains("system-ui"));
    }

    #[test]
    fn an_emoji_font_never_draws_text() {
        let sheet = emoji_sheet();
        assert!(sheet.contains("Apple Color Emoji"));
        // Every range starts past the punctuation, the letters and the digits.
        for range in sheet.split("unicode-range:").skip(1) {
            let range = range.split('}').next().unwrap();
            for part in range.split(',') {
                let first = part.trim_start_matches("U+").split('-').next().unwrap();
                assert!(u32::from_str_radix(first, 16).unwrap() >= 0x200D, "{part}");
            }
        }
    }
}

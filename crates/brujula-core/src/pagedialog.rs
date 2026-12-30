// SPDX-License-Identifier: GPL-3.0-or-later
//! The words of what a page asks for in a dialog. The site writes them, so they are named after
//! it, kept to a length and stripped of what would disguise them.

use crate::sitepermissions::label_of;

/// The longest message of a page that is shown.
pub const MESSAGE: usize = 2000;

/// The longest realm of a password prompt that is shown.
pub const REALM: usize = 200;

/// The site at `url`, as the person is told about it: the host, with its port when it is not the
/// usual one. `None` for what is not a page of the web.
pub fn site_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let web = matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some();
    web.then(|| label_of(url))
}

/// `text` with no control or direction characters and no more than `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    let mut shown = text
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || is_direction(c)));
    let mut out: String = shown.by_ref().take(max).collect();
    if shown.next().is_some() {
        out.push('…');
    }
    out
}

/// The characters that change the direction text is read in, with which one can be made to look
/// like another.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_named_after_its_host() {
        assert_eq!(
            site_of("https://www.example.com/a?b").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_of("http://127.0.0.1:8765/x").as_deref(),
            Some("127.0.0.1:8765")
        );
        assert_eq!(site_of("file:///etc/hosts"), None);
        assert_eq!(site_of("about:blank"), None);
        assert_eq!(site_of("data:text/html,hola"), None);
    }

    #[test]
    fn a_long_message_is_cut_between_characters() {
        assert_eq!(clip("añoñ", 4), "añoñ");
        assert_eq!(clip("añoñ", 3), "año…");
        assert_eq!(clip("", 3), "");
    }

    #[test]
    fn what_would_disguise_a_message_is_left_out() {
        assert_eq!(clip("a\u{0}b\r\nc\u{202e}d\te", 99), "ab\ncd\te");
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! Hostile input: every parser that reads something a web page, an imported file, a model or
//! an extension wrote is fed random text with multi-byte characters, truncated markup and
//! bytes that are not UTF-8. None of them may panic; an error is the right answer.

use brujula_core::ai::markup;
use brujula_core::ext::{css, dnr, messages, pattern};
use brujula_core::{bookmark_import, boosts, https, omnibox, search, sitepermissions};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

const PIECES: &[&str] = &[
    "http",
    "https://",
    "://",
    "a",
    "é",
    "日本",
    "😀",
    "\u{200b}",
    "\u{0}",
    " ",
    "\n",
    "&",
    "&#",
    "&#x",
    ";",
    "&amp;",
    "&#1114112;",
    "**",
    "`",
    "[",
    "](",
    ")",
    "]",
    "<",
    ">",
    "<a ",
    "href=",
    "\"",
    "'",
    "</a>",
    "{",
    "}",
    "/*",
    "*/",
    "@",
    "\\",
    "%",
    "%s",
    "%2",
    "__MSG_",
    "__MSG_x__",
    "$1",
    "*",
    "?",
    ".",
    "..",
    "/",
    "{\"a\":",
    "[",
    "null",
    "\u{feff}",
    "<all_urls>",
    "*://*/*",
    "||",
    "^",
    "|",
    "#",
    "::",
    "url(",
    "!important",
    ";",
    ":",
    "@media",
    "@import",
    "\r\n",
];

fn text(rng: &mut Rng) -> String {
    let n = 1 + (rng.next() % 24) as usize;
    (0..n).map(|_| rng.pick(PIECES)).collect()
}

#[test]
fn parsers_never_panic_on_hostile_text() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let messages = messages::Messages::default();
    for _ in 0..20_000 {
        let t = text(&mut rng);
        let _ = markup::pango(&t);
        let _ = bookmark_import::from_html(&t);
        let _ = bookmark_import::from_chromium_json(&t);
        let _ = bookmark_import::from_mozilla_json(&t);
        let _ = bookmark_import::parse(t.as_bytes());
        let _ = css::important(&t);
        let _ = messages::localize(&t, &messages);
        let _ = messages::locale_candidates(std::slice::from_ref(&t), Some(&t));
        let _ = pattern::glob_match(&t, &text(&mut rng));
        let _ = pattern::any_match(&pattern::parse_all([t.as_str()]), &text(&mut rng));
        let _ = boosts::valid_selector(&t);
        let _ = boosts::valid_color(&t);
        let _ = boosts::host_of(&t);
        let _ = omnibox::resolve(&t, "https://e.test/?q=%s");
        let _ = omnibox::looks_like_address(&t);
        let _ = omnibox::search_url(&t, "https://e.test/?q=%s");
        let _ = https::upgrade(&t);
        let _ = https::host_of(&t);
        let _ = https::referrer(&t, &text(&mut rng));
        let _ = search::form_parts(&t);
        let _ = sitepermissions::origin_of(&t);
        let _ = sitepermissions::label_of(&t);
        let _ = dnr::filter_to_regex(&t);
        let _ = dnr::convert(&t);
        let _ = brujula_core::adblock::normalize_host(&t);
    }
}

#[test]
fn binary_import_files_never_panic() {
    let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..20_000 {
        let n = (rng.next() % 64) as usize;
        let bytes: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        let _ = bookmark_import::parse(&bytes);
        let _ = bookmark_import::unpack_mozlz4(&bytes);
        let _ = bookmark_import::lz4_block(&bytes, (rng.next() % 4096) as usize, 1 << 16);
    }
}

//! History: the web pages visited, newest first. It stays on this computer unless the user
//! turns on its synchronisation, which sends it sealed (see `sync`). Only web addresses are
//! kept, so a saved file cannot make the browser open anything else, and a page seen in a
//! private window never gets here.
//!
//! When the history is synchronised, what the user forgets is remembered for a while, so that
//! it is forgotten on the other devices too and a device that still lists it does not bring it
//! back. A forgotten page is kept as a hash of its address, never the address itself; a cleared
//! stretch of time is just its two ends.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_ENTRIES: usize = 5000;
const MAX_TITLE: usize = 200;
const MAX_URL: usize = 2048;
const MAX_FORGOTTEN: usize = 2000;
const MAX_CLEARED: usize = 100;
/// How long what was forgotten is remembered: a device that stays off longer than this may
/// bring a page back.
const FORGET_LIFETIME_MS: u64 = 90 * 24 * 3600 * 1000;
/// Length of [`Forgotten::page`]: half a SHA-256, in hexadecimal.
const PAGE_HASH_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// How many times it was opened.
    #[serde(default)]
    pub visits: u32,
    /// The last time it was opened, in milliseconds since 1970.
    #[serde(default)]
    pub last: u64,
}

/// A page the user took out of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forgotten {
    /// Hash of the address ([`page_hash`]), so the list of what was forgotten cannot be read.
    pub page: String,
    /// When it was forgotten: a visit after this is a new one and stays.
    pub at: u64,
}

/// A stretch of time the user cleared: every visit in it is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cleared {
    pub from: u64,
    pub until: u64,
}

/// What [`History::merge_synced`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Merged {
    /// Pages that were not here.
    pub added: usize,
    /// Pages that were here and got a later visit or a title.
    pub updated: usize,
    /// Pages forgotten on another device.
    pub removed: usize,
}

impl Merged {
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    items: Vec<Visit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forgotten: Vec<Forgotten>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cleared: Vec<Cleared>,
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// The same page spelled two ways (a trailing slash, an anchor) is one entry.
fn key(url: &str) -> &str {
    url.split('#').next().unwrap_or(url).trim_end_matches('/')
}

/// What a forgotten page is remembered as: the same for the same page on every device, and
/// not the address.
pub fn page_hash(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"brujula-history\0");
    hasher.update(key(url).as_bytes());
    hasher.finalize()[..PAGE_HASH_LEN / 2]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_page_hash(text: &str) -> bool {
    text.len() == PAGE_HASH_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TITLE)
        .collect()
}

impl History {
    pub fn from_json(text: &str) -> Self {
        Self::parse(text).unwrap_or_default()
    }

    /// Reads a saved history, or `None` when the text is not one. The browser then keeps the
    /// file aside instead of writing an empty history over it.
    pub fn parse(text: &str) -> Option<Self> {
        let mut h: Self = serde_json::from_str(text).ok()?;
        h.items.retain(|i| is_web(&i.url) && i.url.len() <= MAX_URL);
        for i in &mut h.items {
            i.title = clean_title(&i.title);
        }
        h.items.sort_by_key(|i| std::cmp::Reverse(i.last));
        h.items.truncate(MAX_ENTRIES);
        h.forgotten.retain(|f| is_page_hash(&f.page));
        h.forgotten.truncate(MAX_FORGOTTEN);
        h.cleared.retain(|c| c.from <= c.until);
        h.cleared.truncate(MAX_CLEARED);
        Some(h)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Notes that `url` was opened at `now`. Returns false for what is not kept.
    pub fn record(&mut self, url: &str, title: &str, now: u64) -> bool {
        if !is_web(url) || url.len() > MAX_URL {
            return false;
        }
        let title = clean_title(title);
        let existing = self.items.iter().position(|i| key(&i.url) == key(url));
        let mut entry = match existing {
            Some(at) => self.items.remove(at),
            None => Visit {
                url: url.to_owned(),
                title: String::new(),
                visits: 0,
                last: 0,
            },
        };
        entry.url = url.to_owned();
        if !title.is_empty() {
            entry.title = title;
        }
        entry.visits = entry.visits.saturating_add(1);
        entry.last = now;
        self.items.insert(0, entry);
        self.items.truncate(MAX_ENTRIES);
        true
    }

    /// Adds the pages visited in another browser. A page that is already here keeps its entry
    /// (the visits add up, the later time wins); the rest are put in by date. Returns how many
    /// pages were new. What does not fit in the history is the oldest.
    pub fn import(&mut self, visits: impl IntoIterator<Item = Visit>) -> usize {
        let mut at: std::collections::HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, v)| (key(&v.url).to_owned(), i))
            .collect();
        let mut added = 0;
        for v in visits {
            if !is_web(&v.url) || v.url.len() > MAX_URL {
                continue;
            }
            match at.get(key(&v.url)) {
                Some(&i) => {
                    let mine = &mut self.items[i];
                    mine.visits = mine.visits.saturating_add(v.visits);
                    mine.last = mine.last.max(v.last);
                    if mine.title.is_empty() {
                        mine.title = clean_title(&v.title);
                    }
                }
                None => {
                    at.insert(key(&v.url).to_owned(), self.items.len());
                    self.items.push(Visit {
                        title: clean_title(&v.title),
                        ..v
                    });
                    added += 1;
                }
            }
        }
        self.items.sort_by_key(|i| std::cmp::Reverse(i.last));
        self.items.truncate(MAX_ENTRIES);
        added
    }

    /// Gives a title to a page that already has an entry (the title often arrives after the
    /// page does).
    /// Returns whether anything changed: pages that keep setting the same title (a video in a
    /// tab at the back, a chat) do not ask for the history to be written again.
    pub fn set_title(&mut self, url: &str, title: &str) -> bool {
        let title = clean_title(title);
        if title.is_empty() {
            return false;
        }
        match self.items.iter_mut().find(|i| key(&i.url) == key(url)) {
            Some(i) if i.title != title => {
                i.title = title;
                true
            }
            _ => false,
        }
    }

    pub fn items(&self) -> &[Visit] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn remove(&mut self, url: &str) {
        self.items.retain(|i| key(&i.url) != key(url));
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Forgets what was visited at or after `since`.
    pub fn clear_since(&mut self, since: u64) {
        self.items.retain(|i| i.last < since);
    }

    /// Whether a visit to `url` at `last` is one the user forgot.
    fn is_forgotten(&self, url: &str, last: u64) -> bool {
        if self
            .cleared
            .iter()
            .any(|c| c.from <= last && last <= c.until)
        {
            return true;
        }
        if self.forgotten.is_empty() {
            return false;
        }
        let page = page_hash(url);
        self.forgotten
            .iter()
            .any(|f| f.at >= last && f.page == page)
    }

    /// Drops what was forgotten too long ago to matter (or too much of it).
    fn prune_forgotten(&mut self, now: u64) {
        self.forgotten
            .retain(|f| now.saturating_sub(f.at) < FORGET_LIFETIME_MS);
        self.forgotten.sort_by_key(|f| std::cmp::Reverse(f.at));
        self.forgotten.truncate(MAX_FORGOTTEN);
        self.cleared
            .retain(|c| now.saturating_sub(c.until) < FORGET_LIFETIME_MS);
        self.cleared.sort_by_key(|c| std::cmp::Reverse(c.until));
        self.cleared.truncate(MAX_CLEARED);
    }

    fn note_forgotten(&mut self, page: String, at: u64) -> bool {
        match self.forgotten.iter_mut().find(|f| f.page == page) {
            Some(f) if f.at >= at => false,
            Some(f) => {
                f.at = at;
                true
            }
            None => {
                self.forgotten.push(Forgotten { page, at });
                true
            }
        }
    }

    fn note_cleared(&mut self, new: Cleared) -> bool {
        if new.from > new.until
            || self
                .cleared
                .iter()
                .any(|c| c.from <= new.from && new.until <= c.until)
        {
            return false;
        }
        // The stretches the new one covers say nothing more.
        self.cleared
            .retain(|c| !(new.from <= c.from && c.until <= new.until));
        self.cleared.push(new);
        true
    }

    /// [`History::remove`], remembered so the other devices forget the page too.
    pub fn forget(&mut self, url: &str, now: u64) {
        self.remove(url);
        if is_web(url) {
            self.note_forgotten(page_hash(url), now);
            self.prune_forgotten(now);
        }
    }

    /// [`History::clear_since`], remembered so the other devices clear that stretch too.
    pub fn forget_since(&mut self, since: u64, now: u64) {
        self.clear_since(since);
        self.note_cleared(Cleared {
            from: since,
            until: now,
        });
        self.prune_forgotten(now);
    }

    /// [`History::clear`], remembered so the other devices clear theirs too.
    pub fn forget_all(&mut self, now: u64) {
        self.clear();
        // Everything up to now is gone, which covers whatever was forgotten before.
        self.forgotten.clear();
        self.cleared = vec![Cleared {
            from: 0,
            until: now,
        }];
    }

    /// The pages forgotten that are still remembered.
    pub fn forgotten(&self) -> &[Forgotten] {
        &self.forgotten
    }

    /// The stretches cleared that are still remembered.
    pub fn cleared(&self) -> &[Cleared] {
        &self.cleared
    }

    /// Brings in what another device says: what it forgot is forgotten here, and the pages it
    /// visited are added unless they were forgotten (here or there) after that visit. A page
    /// that is on both keeps the later visit and the higher count, so merging the same thing
    /// twice changes nothing. Times from the future are brought back to `now`: a device with a
    /// wrong clock cannot make a page unforgettable.
    pub fn merge_synced(
        &mut self,
        visits: &[Visit],
        forgotten: &[Forgotten],
        cleared: &[Cleared],
        now: u64,
    ) -> Merged {
        let mut merged = Merged::default();
        for f in forgotten.iter().take(MAX_FORGOTTEN) {
            if is_page_hash(&f.page) && now.saturating_sub(f.at) < FORGET_LIFETIME_MS {
                self.note_forgotten(f.page.clone(), f.at.min(now));
            }
        }
        for c in cleared.iter().take(MAX_CLEARED) {
            let until = c.until.min(now);
            if now.saturating_sub(until) < FORGET_LIFETIME_MS {
                self.note_cleared(Cleared {
                    from: c.from,
                    until,
                });
            }
        }
        let before = self.items.len();
        let items = std::mem::take(&mut self.items);
        self.items = items
            .into_iter()
            .filter(|v| !self.is_forgotten(&v.url, v.last))
            .collect();
        merged.removed = before - self.items.len();

        let mut at: std::collections::HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, v)| (key(&v.url).to_owned(), i))
            .collect();
        for v in visits.iter().take(MAX_ENTRIES) {
            let last = v.last.min(now);
            if !is_web(&v.url) || v.url.len() > MAX_URL || self.is_forgotten(&v.url, last) {
                continue;
            }
            let title = clean_title(&v.title);
            match at.get(key(&v.url)) {
                Some(&i) => {
                    let mine = &mut self.items[i];
                    let newer = last > mine.last;
                    let better_title = !title.is_empty()
                        && title != mine.title
                        && (newer || mine.title.is_empty());
                    if newer || better_title || v.visits > mine.visits {
                        merged.updated += 1;
                    }
                    if better_title {
                        mine.title = title;
                    }
                    mine.last = mine.last.max(last);
                    mine.visits = mine.visits.max(v.visits);
                }
                None => {
                    at.insert(key(&v.url).to_owned(), self.items.len());
                    self.items.push(Visit {
                        url: v.url.clone(),
                        title,
                        visits: v.visits.max(1),
                        last,
                    });
                    merged.added += 1;
                }
            }
        }
        self.items.sort_by_key(|i| std::cmp::Reverse(i.last));
        self.items.truncate(MAX_ENTRIES);
        self.prune_forgotten(now);
        merged
    }

    /// Entries whose title or address contains every word of `query`, the most visited and
    /// most recent first.
    /// The front pages of the sites opened most, best first: the address and a short name. One per
    /// site, and only of sites seen more than once.
    pub fn favourites(&self, limit: usize) -> Vec<(String, String)> {
        let mut sites: std::collections::BTreeMap<String, (u32, u64)> = Default::default();
        for v in &self.items {
            let Ok(url) = url::Url::parse(&v.url) else {
                continue;
            };
            if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
                continue;
            }
            let site = sites.entry(url.origin().ascii_serialization()).or_default();
            site.0 = site.0.saturating_add(v.visits);
            site.1 = site.1.max(v.last);
        }
        let mut sites: Vec<_> = sites.into_iter().filter(|(_, (n, _))| *n > 1).collect();
        sites.sort_by_key(|(_, seen)| std::cmp::Reverse(*seen));
        sites
            .into_iter()
            .take(limit)
            .map(|(origin, _)| {
                let host = origin
                    .split_once("://")
                    .map_or(origin.as_str(), |(_, h)| h)
                    .trim_start_matches("www.")
                    .to_owned();
                (format!("{origin}/"), host)
            })
            .collect()
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<&Visit> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(usize, &Visit)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                let hay = format!("{} {}", i.title, i.url).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        // Stable: ties keep the newest first.
        found.sort_by(|a, b| b.1.visits.cmp(&a.1.visits).then(a.0.cmp(&b.0)));
        found.into_iter().take(limit).map(|(_, v)| v).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favourites_are_one_per_site_and_never_a_single_visit() {
        let mut h = History::default();
        for t in 1..=3 {
            h.record("https://www.a.test/x", "A", t * 1_000_000);
        }
        h.record("https://www.a.test/y", "A", 9_000_000);
        h.record("https://once.test/", "Once", 9_500_000);
        let got = h.favourites(8);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, "https://www.a.test/");
        assert_eq!(got[0].1, "a.test");
        assert!(h.favourites(0).is_empty());
    }

    #[test]
    fn a_page_visited_again_moves_to_the_front_and_counts() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 1);
        h.record("https://b.example/", "B", 2);
        h.record("https://a.example/#top", "", 3);
        assert_eq!(h.len(), 2);
        assert_eq!(h.items()[0].url, "https://a.example/#top");
        assert_eq!(h.items()[0].visits, 2);
        // An empty title does not erase the one known.
        assert_eq!(h.items()[0].title, "A");
    }

    #[test]
    fn only_web_pages_are_kept() {
        let mut h = History::default();
        assert!(!h.record("javascript:alert(1)", "x", 1));
        assert!(!h.record("file:///etc/passwd", "x", 1));
        assert!(!h.record("brujula-ext://abc/page.html", "x", 1));
        assert!(h.is_empty());
        let loaded = History::from_json(
            r#"{"items":[{"url":"data:text/html,hi","title":"x"},{"url":"http://ok.example/","title":"ok","last":5}]}"#,
        );
        assert_eq!(loaded.len(), 1);
    }

    #[test]
    fn search_needs_every_word_and_prefers_what_is_visited_most() {
        let mut h = History::default();
        h.record("https://rust-lang.org/", "Rust", 1);
        h.record("https://gtk.org/", "GTK toolkit", 2);
        h.record("https://rust-lang.org/", "Rust", 3);
        h.record("https://rust.example/blog", "Rust blog", 4);
        let found = h.search("rust", 10);
        assert_eq!(found[0].url, "https://rust-lang.org/");
        assert_eq!(found.len(), 2);
        assert!(h.search("rust gtk", 10).is_empty());
        assert!(h.search("   ", 10).is_empty());
        assert_eq!(h.search("rust", 1).len(), 1);
    }

    #[test]
    fn titles_arrive_late_and_are_cleaned() {
        let mut h = History::default();
        h.record("https://a.example/", "", 1);
        assert!(h.set_title("https://a.example", "Nuevo\ntítulo"));
        assert_eq!(h.items()[0].title, "Nuevotítulo");
    }

    #[test]
    fn a_title_that_is_already_there_changes_nothing() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 1);
        // The same title again, an empty one and a page that was never visited.
        assert!(!h.set_title("https://a.example/", "A"));
        assert!(!h.set_title("https://a.example/", ""));
        assert!(!h.set_title("https://nowhere.example/", "A"));
        assert!(h.set_title("https://a.example/", "B"));
        assert_eq!(h.items()[0].title, "B");
    }

    #[test]
    fn forgetting_by_page_by_time_and_all() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 10);
        h.record("https://b.example/", "B", 20);
        h.record("https://c.example/", "C", 30);
        h.clear_since(20);
        assert_eq!(h.len(), 1);
        h.remove("https://a.example");
        assert!(h.is_empty());
        h.record("https://a.example/", "A", 1);
        h.clear();
        assert!(h.is_empty());
    }

    #[test]
    fn the_list_is_limited_and_survives_a_round_trip() {
        let mut h = History::default();
        for i in 0..(MAX_ENTRIES + 10) {
            h.record(&format!("https://e{i}.example/"), "", i as u64);
        }
        assert_eq!(h.len(), MAX_ENTRIES);
        let again = History::from_json(&h.to_json());
        assert_eq!(again, h);
    }

    #[test]
    fn imported_pages_merge_with_what_is_here_and_stay_in_order() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 5_000);
        let visit = |url: &str, title: &str, visits: u32, last: u64| Visit {
            url: url.into(),
            title: title.into(),
            visits,
            last,
        };
        let added = h.import(vec![
            visit("https://a.example", "", 4, 9_000),
            visit("https://b.example/", "B\u{7}", 2, 7_000),
            visit("javascript:alert(1)", "x", 1, 8_000),
            visit("https://old.example/", "Old", 1, 1_000),
        ]);
        assert_eq!(added, 2);
        let urls: Vec<&str> = h.items().iter().map(|v| v.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://a.example/",
                "https://b.example/",
                "https://old.example/"
            ]
        );
        // The existing entry gained the visits and the later time, and kept its title.
        assert_eq!((h.items()[0].visits, h.items()[0].last), (5, 9_000));
        assert_eq!(h.items()[0].title, "A");
        assert_eq!(h.items()[1].title, "B");
    }

    #[test]
    fn importing_never_grows_the_history_past_its_limit() {
        let mut h = History::default();
        let many = (0..MAX_ENTRIES as u64 + 100).map(|n| Visit {
            url: format!("https://s{n}.example/"),
            title: String::new(),
            visits: 1,
            last: n,
        });
        h.import(many);
        assert_eq!(h.len(), MAX_ENTRIES);
        // The newest are the ones kept.
        assert_eq!(h.items()[0].last, MAX_ENTRIES as u64 + 99);
    }

    const DAY: u64 = 24 * 3600 * 1000;
    const NOW: u64 = 400 * DAY;

    fn visit(url: &str, title: &str, visits: u32, last: u64) -> Visit {
        Visit {
            url: url.into(),
            title: title.into(),
            visits,
            last,
        }
    }

    #[test]
    fn a_forgotten_page_is_remembered_without_its_address() {
        let mut h = History::default();
        h.record("https://secreto.example/pagina", "Secreto", NOW - DAY);
        h.record("https://otra.example/", "Otra", NOW - DAY);
        h.forget("https://secreto.example/pagina/#arriba", NOW);
        assert_eq!(h.len(), 1);
        assert_eq!(h.forgotten().len(), 1);
        assert_eq!(h.forgotten()[0].at, NOW);
        let saved = h.to_json();
        assert!(!saved.contains("secreto"), "{saved}");
        assert_eq!(History::parse(&saved), Some(h.clone()));
        // The same page spelled another way is the same hash; another page is another.
        assert_eq!(
            page_hash("https://secreto.example/pagina"),
            page_hash("https://secreto.example/pagina/#x")
        );
        assert_ne!(
            page_hash("https://secreto.example/pagina"),
            page_hash("https://secreto.example/")
        );
        assert!(is_page_hash(&page_hash("https://a.example/")));
        // Forgetting it again later only moves the time.
        h.forget("https://secreto.example/pagina", NOW + 5);
        assert_eq!(h.forgotten().len(), 1);
        assert_eq!(h.forgotten()[0].at, NOW + 5);
        // What is not a web page leaves no trace.
        h.forget("javascript:alert(1)", NOW);
        assert_eq!(h.forgotten().len(), 1);
    }

    #[test]
    fn a_history_that_never_forgot_is_saved_as_before() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 1);
        h.remove("https://a.example/");
        h.clear_since(0);
        h.clear();
        assert_eq!(h.to_json(), r#"{"items":[]}"#);
    }

    #[test]
    fn clearing_a_stretch_or_everything_is_remembered_as_its_two_ends() {
        let mut h = History::default();
        h.record("https://a.example/", "A", NOW - 3 * DAY);
        h.record("https://b.example/", "B", NOW - DAY / 2);
        h.forget_since(NOW - DAY, NOW);
        assert_eq!(h.len(), 1);
        assert_eq!(
            h.cleared(),
            [Cleared {
                from: NOW - DAY,
                until: NOW
            }]
        );
        // A shorter stretch inside it says nothing new; a longer one takes its place.
        h.forget_since(NOW - DAY / 2, NOW);
        assert_eq!(h.cleared().len(), 1);
        h.forget_since(NOW - 2 * DAY, NOW + 1);
        assert_eq!(h.cleared().len(), 1);
        assert_eq!(h.cleared()[0].from, NOW - 2 * DAY);
        h.forget("https://a.example/", NOW);
        h.forget_all(NOW + 2);
        assert!(h.is_empty() && h.forgotten().is_empty());
        assert_eq!(
            h.cleared(),
            [Cleared {
                from: 0,
                until: NOW + 2
            }]
        );
    }

    #[test]
    fn merging_what_another_device_visited_and_forgot() {
        let mut h = History::default();
        h.record("https://mine.example/", "Mine", NOW - 5 * DAY);
        h.record("https://both.example/", "", NOW - 5 * DAY);
        h.record("https://gone.example/", "Gone", NOW - 5 * DAY);
        h.record("https://again.example/", "Again", NOW - DAY);
        let forgotten = [
            Forgotten {
                page: page_hash("https://gone.example"),
                at: NOW - 4 * DAY,
            },
            // Forgotten there before it was visited again here: it stays.
            Forgotten {
                page: page_hash("https://again.example/"),
                at: NOW - 2 * DAY,
            },
        ];
        let visits = [
            visit("https://theirs.example/", "Theirs\u{7}", 0, NOW - 2 * DAY),
            visit("https://both.example", "Both", 7, NOW - 6 * DAY),
            visit("https://gone.example/", "Gone", 1, NOW - 5 * DAY),
            visit("javascript:alert(1)", "x", 1, NOW),
        ];
        let merged = h.merge_synced(&visits, &forgotten, &[], NOW);
        assert_eq!(
            merged,
            Merged {
                added: 1,
                updated: 1,
                removed: 1
            }
        );
        let urls: Vec<&str> = h.items().iter().map(|v| v.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://again.example/",
                "https://theirs.example/",
                "https://both.example/",
                "https://mine.example/"
            ]
        );
        let both = h.items().iter().find(|v| v.url.contains("both")).unwrap();
        // It got the title it lacked and the higher count, and kept its later visit.
        assert_eq!((both.title.as_str(), both.visits), ("Both", 7));
        assert_eq!(both.last, NOW - 5 * DAY);
        let theirs = h.items().iter().find(|v| v.url.contains("theirs")).unwrap();
        assert_eq!((theirs.title.as_str(), theirs.visits), ("Theirs", 1));
        // What they forgot is now remembered here too, so a third device cannot bring it back.
        assert_eq!(h.forgotten().len(), 2);
        assert!(!h.merge_synced(&visits, &forgotten, &[], NOW).changed());
    }

    #[test]
    fn a_stretch_cleared_on_another_device_is_cleared_here() {
        let mut h = History::default();
        h.record("https://before.example/", "", NOW - 10 * DAY);
        h.record("https://inside.example/", "", NOW - 5 * DAY);
        h.record("https://after.example/", "", NOW - DAY);
        let cleared = [Cleared {
            from: NOW - 6 * DAY,
            until: NOW - 4 * DAY,
        }];
        let visits = [visit("https://also-inside.example/", "", 1, NOW - 5 * DAY)];
        let merged = h.merge_synced(&visits, &[], &cleared, NOW);
        assert_eq!((merged.added, merged.removed), (0, 1));
        assert_eq!(h.len(), 2);
        assert_eq!(h.cleared(), cleared);
    }

    #[test]
    fn a_device_with_a_wrong_clock_cannot_plant_the_future() {
        let mut h = History::default();
        let far = NOW + 1000 * DAY;
        let visits = [visit("https://a.example/", "A", 1, far)];
        let forgotten = [Forgotten {
            page: page_hash("https://b.example/"),
            at: far,
        }];
        let cleared = [Cleared {
            from: 0,
            until: far,
        }];
        // The stretch it cleared "until the year after next" ends now, and so does its visit:
        // the visit falls inside and is not taken.
        assert!(!h.merge_synced(&visits, &forgotten, &cleared, NOW).changed());
        assert_eq!(h.cleared()[0].until, NOW);
        assert_eq!(h.forgotten()[0].at, NOW);
        // A page seen after that is kept, and can be forgotten.
        h.record("https://b.example/", "B", NOW + 1);
        assert_eq!(h.len(), 1);
        h.forget("https://b.example/", NOW + 2);
        assert!(h.is_empty());
    }

    #[test]
    fn what_was_forgotten_long_ago_is_dropped_and_a_bad_list_is_cleaned() {
        let mut h = History::default();
        h.forget("https://a.example/", NOW - FORGET_LIFETIME_MS - 1);
        h.forget_since(0, NOW - FORGET_LIFETIME_MS - 1);
        h.forget("https://b.example/", NOW);
        assert_eq!((h.forgotten().len(), h.cleared().len()), (1, 0));
        // Old ones from another device are not taken either.
        let old = [Forgotten {
            page: page_hash("https://c.example/"),
            at: NOW - FORGET_LIFETIME_MS,
        }];
        let bad = [
            Forgotten {
                page: "https://plain.example/".into(),
                at: NOW,
            },
            Forgotten {
                page: "XYZ".repeat(11),
                at: NOW,
            },
        ];
        h.merge_synced(&[], &old, &[], NOW);
        h.merge_synced(&[], &bad, &[Cleared { from: 9, until: 3 }], NOW);
        assert_eq!((h.forgotten().len(), h.cleared().len()), (1, 0));
        let loaded = History::parse(
            r#"{"items":[],"forgotten":[{"page":"../../etc","at":1},{"page":"00112233445566778899aabbccddeeff","at":2}],"cleared":[{"from":5,"until":1},{"from":1,"until":5}]}"#,
        )
        .unwrap();
        assert_eq!((loaded.forgotten().len(), loaded.cleared().len()), (1, 1));
    }

    #[test]
    fn a_saved_history_reads_back_and_a_broken_one_is_told_apart() {
        let mut h = History::default();
        h.record("https://example.com/", "Example", 5);
        let saved = h.to_json();
        assert_eq!(History::parse(&saved), Some(h));
        // Neither a cut-off file nor something else may pass for an empty history, or the next
        // save would write that over the pages the person had.
        assert_eq!(History::parse(&saved[..saved.len() / 2]), None);
        assert_eq!(History::parse("not json"), None);
        assert_eq!(History::parse("{}"), Some(History::default()));
    }
}

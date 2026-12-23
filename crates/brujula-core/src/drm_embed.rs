// SPDX-License-Identifier: GPL-3.0-or-later
//! How Brújula and the DRM player talk while the player is shown inside a tab.
//!
//! The player (see [`crate::drm_player`]) has no window. It draws the page off screen, leaves
//! each picture in a file in memory and says so; Brújula paints it in the tab and sends back the
//! mouse and the keyboard. Both ways it is one JSON object per line. The page is a stranger, so
//! what comes from the player is checked here before anything uses it.

use serde::Deserialize;
use serde_json::json;

/// What the player puts before its messages; any other line it prints is not one.
const MARK: &str = "@brujula ";
/// How many pictures the player keeps per tab.
pub const SLOTS: u32 = 2;
/// The longest side of a picture, in pixels, and the longest texts that are taken.
const MAX_SIDE: u32 = 16_384;
const MAX_URL: usize = 8 * 1024;
const MAX_TITLE: usize = 512;
/// The largest text the page may put in the clipboard, in bytes.
const MAX_COPY: usize = 4 * 1024 * 1024;
/// The largest icon, in base 64.
const MAX_ICON: usize = 64 * 1024;
/// The longest options of a passkey, in bytes, and the longest name of a request.
const MAX_OPTIONS: usize = 256 * 1024;
const MAX_REQUEST: usize = 80;
/// The longest line that is read.
pub const MAX_LINE: u64 = 8 * 1024 * 1024;

/// What the player says about one tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A picture of `w`×`h` pixels (BGRA, no padding) is in the file of `slot`.
    Frame {
        slot: u32,
        w: u32,
        h: u32,
        /// Thousandths of a pixel per point.
        scale: u32,
    },
    Page {
        url: String,
        title: String,
        back: bool,
        forward: bool,
    },
    /// The icon of the site, a PNG.
    Icon(Vec<u8>),
    Loading(bool),
    Failed(String),
    /// The pointer over the page, as CSS names it.
    Cursor(&'static str),
    Fullscreen(bool),
    Audible(bool),
    /// The page wants this address in another tab.
    Open(String),
    /// The text the person copied.
    Copied(String),
    /// The page closed itself.
    Closed,
    /// A page asks for a passkey, and gives up asking.
    Passkey(Passkey),
    PasskeyCancelled(String),
}

/// A request for a passkey. The origins are those of the frame that asked and of the page it is
/// in, as the player knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passkey {
    pub id: String,
    pub create: bool,
    pub options: String,
    pub origin: String,
    pub top: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// The player is up. The text says why Widevine could not be prepared, empty when it was.
    Ready(String),
    Tab(u32, Event),
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    ev: String,
    id: u32,
    slot: u32,
    w: u32,
    h: u32,
    scale: f64,
    on: bool,
    back: bool,
    forward: bool,
    url: String,
    title: String,
    why: String,
    text: String,
    png: String,
    widevine: String,
    rid: String,
    options: String,
    origin: String,
    top: String,
    #[serde(rename = "type")]
    kind: String,
}

fn cut(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// `url` in its escaped form, if it is a web address of a reasonable length.
pub fn web_address(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let ok = matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some()
        && parsed.as_str().len() <= MAX_URL;
    ok.then(|| parsed.as_str().to_owned())
}

/// Reads a line of the player; `None` for anything that is not a message this version knows.
pub fn parse(line: &str) -> Option<Message> {
    let raw: Raw = serde_json::from_str(line.strip_prefix(MARK)?).ok()?;
    let event = match raw.ev.as_str() {
        "ready" => return Some(Message::Ready(cut(&raw.widevine, MAX_TITLE))),
        "frame" => {
            let fits = |side: u32| (1..=MAX_SIDE).contains(&side);
            if raw.slot >= SLOTS || !fits(raw.w) || !fits(raw.h) {
                return None;
            }
            Event::Frame {
                slot: raw.slot,
                w: raw.w,
                h: raw.h,
                scale: (raw.scale.clamp(0.1, 10.0) * 1000.0) as u32,
            }
        }
        "page" => Event::Page {
            url: web_address(&raw.url)?,
            title: cut(&raw.title, MAX_TITLE),
            back: raw.back,
            forward: raw.forward,
        },
        "icon" => Event::Icon(icon(&raw.png)?),
        "loading" => Event::Loading(raw.on),
        "failed" => Event::Failed(cut(&raw.why, MAX_TITLE)),
        "cursor" => Event::Cursor(cursor(&raw.kind)),
        "fullscreen" => Event::Fullscreen(raw.on),
        "audible" => Event::Audible(raw.on),
        "open" => Event::Open(web_address(&raw.url)?),
        "copied" if raw.text.len() <= MAX_COPY => Event::Copied(raw.text),
        "closed" => Event::Closed,
        "passkey" => Event::Passkey(Passkey {
            create: match raw.kind.as_str() {
                "create" => true,
                "get" => false,
                _ => return None,
            },
            origin: origin(&raw.origin)?,
            top: origin(&raw.top)?,
            id: request_id(raw.rid)?,
            options: Some(raw.options).filter(|o| o.len() <= MAX_OPTIONS)?,
        }),
        "passkey-cancel" => Event::PasskeyCancelled(request_id(raw.rid)?),
        _ => return None,
    };
    Some(Message::Tab(raw.id, event))
}

/// `text` if it is the origin of a web page and nothing else.
fn origin(text: &str) -> Option<String> {
    let parsed = url::Url::parse(text).ok()?;
    let own = parsed.origin().ascii_serialization();
    (matches!(parsed.scheme(), "http" | "https") && own == text).then_some(own)
}

/// The name the page's script gives to a request.
fn request_id(text: String) -> Option<String> {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    ((8..=MAX_REQUEST).contains(&text.len()) && text.bytes().all(plain)).then_some(text)
}

/// The icon the player sends, in base 64. Only a small PNG is one.
fn icon(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    if text.len() > MAX_ICON {
        return None;
    }
    let png = base64::engine::general_purpose::STANDARD
        .decode(text)
        .ok()?;
    png.starts_with(b"\x89PNG\r\n\x1a\n").then_some(png)
}

/// The CSS name of a pointer of Chromium's.
fn cursor(kind: &str) -> &'static str {
    match kind {
        "hand" => "pointer",
        "text" => "text",
        "vertical-text" => "vertical-text",
        "none" => "none",
        "wait" => "wait",
        "progress" => "progress",
        "help" => "help",
        "crosshair" => "crosshair",
        "move" => "move",
        "grab" => "grab",
        "grabbing" => "grabbing",
        "not-allowed" | "no-drop" => "not-allowed",
        "zoom-in" => "zoom-in",
        "zoom-out" => "zoom-out",
        "col-resize" | "e-resize" | "w-resize" | "ew-resize" => "ew-resize",
        "row-resize" | "n-resize" | "s-resize" | "ns-resize" => "ns-resize",
        "ne-resize" | "sw-resize" | "nesw-resize" => "nesw-resize",
        "nw-resize" | "se-resize" | "nwse-resize" => "nwse-resize",
        _ => "default",
    }
}

/// The name Electron gives to a key that writes nothing (or that does more than write), from
/// the name GDK gives it.
pub fn named_key(gdk: &str) -> Option<&'static str> {
    Some(match gdk {
        "Return" | "KP_Enter" | "ISO_Enter" => "Enter",
        "Escape" => "Escape",
        "BackSpace" => "Backspace",
        "Tab" | "ISO_Left_Tab" => "Tab",
        "Delete" | "KP_Delete" => "Delete",
        "Insert" | "KP_Insert" => "Insert",
        "Left" | "KP_Left" => "Left",
        "Right" | "KP_Right" => "Right",
        "Up" | "KP_Up" => "Up",
        "Down" | "KP_Down" => "Down",
        "Home" | "KP_Home" => "Home",
        "End" | "KP_End" => "End",
        "Page_Up" | "KP_Page_Up" => "PageUp",
        "Page_Down" | "KP_Page_Down" => "PageDown",
        "AudioPlay" | "AudioPause" => "MediaPlayPause",
        _ => return None,
    })
}

/// A kind of key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Down,
    Char,
    Up,
}

/// Keys held while something else happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub left: bool,
    pub middle: bool,
    pub right: bool,
}

impl Held {
    fn names(self) -> Vec<&'static str> {
        [
            (self.shift, "shift"),
            (self.control, "control"),
            (self.alt, "alt"),
            (self.left, "leftButtonDown"),
            (self.middle, "middleButtonDown"),
            (self.right, "rightButtonDown"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
}

/// How a tab starts: its page, its size in points and the pixels of a point.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub url: String,
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    pub private: bool,
}

/// What Brújula asks of the player.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Open(Open),
    Load(String),
    Back,
    Forward,
    Reload,
    Size(i32, i32),
    /// Whether the tab is on show: hidden, it goes on sounding and draws nothing.
    Show(bool),
    Focus,
    Mute(bool),
    Zoom(f64),
    /// The picture in this slot was read and may be written again.
    Ack(u32),
    Key(Key, String, Held),
    /// Text written with an input method, or pasted.
    Text(String),
    MouseMove(i32, i32, Held),
    MouseLeave,
    /// Button (1 left, 2 middle, 3 right), whether it goes down, where, and how many clicks.
    Button(u32, bool, i32, i32, i32, Held),
    /// Where, how far each way in points, and whether it comes from a touchpad.
    Wheel(i32, i32, f64, f64, bool, Held),
    Copy {
        cut: bool,
    },
    /// `undo`, `redo` or `selectAll`.
    Edit(&'static str),
    LeaveFullscreen,
    /// The answer to the request with this name, in JSON: `ok` or `err` and `msg`.
    Passkey(String, serde_json::Value),
    Close,
}

/// The line that says `ask` about tab `id`, without the end of line.
pub fn line(id: u32, ask: &Ask) -> String {
    let input = |event: serde_json::Value| json!({"id": id, "op": "input", "event": event});
    match ask {
        Ask::Open(o) => json!({
            "id": id, "op": "open", "url": o.url, "w": o.w.max(1), "h": o.h.max(1),
            "scale": o.scale.clamp(0.5, 4.0), "private": o.private,
        }),
        Ask::Load(url) => json!({"id": id, "op": "load", "url": url}),
        Ask::Back => json!({"id": id, "op": "back"}),
        Ask::Forward => json!({"id": id, "op": "forward"}),
        Ask::Reload => json!({"id": id, "op": "reload"}),
        Ask::Size(w, h) => json!({"id": id, "op": "size", "w": w.max(&1), "h": h.max(&1)}),
        Ask::Show(on) => json!({"id": id, "op": "show", "on": on}),
        Ask::Focus => json!({"id": id, "op": "focus", "on": true}),
        Ask::Mute(on) => json!({"id": id, "op": "mute", "on": on}),
        Ask::Zoom(factor) => {
            json!({"id": id, "op": "zoom", "factor": factor.clamp(0.25, 5.0)})
        }
        Ask::Ack(slot) => json!({"id": id, "op": "ack", "slot": slot}),
        Ask::Key(kind, code, held) => input(json!({
            "type": match kind { Key::Down => "keyDown", Key::Char => "char", Key::Up => "keyUp" },
            "keyCode": code, "modifiers": held.names(),
        })),
        Ask::Text(text) => json!({"id": id, "op": "paste", "text": text}),
        Ask::MouseMove(x, y, held) => {
            input(json!({"type": "mouseMove", "x": x, "y": y, "modifiers": held.names()}))
        }
        Ask::MouseLeave => input(json!({"type": "mouseLeave", "x": -1, "y": -1})),
        Ask::Button(button, down, x, y, clicks, held) => input(json!({
            "type": if *down { "mouseDown" } else { "mouseUp" },
            "x": x, "y": y, "clickCount": clicks, "modifiers": held.names(),
            "button": match button { 2 => "middle", 3 => "right", _ => "left" },
        })),
        Ask::Wheel(x, y, dx, dy, precise, held) => input(json!({
            "type": "mouseWheel", "x": x, "y": y, "canScroll": true,
            // Electron counts them the other way round: up and to the left are positive.
            "deltaX": -dx.round() as i64, "deltaY": -dy.round() as i64,
            "hasPreciseScrollingDeltas": precise, "modifiers": held.names(),
        })),
        Ask::Copy { cut } => json!({"id": id, "op": "copy", "cut": cut}),
        Ask::Edit(what) => json!({"id": id, "op": "edit", "what": what}),
        Ask::LeaveFullscreen => json!({"id": id, "op": "unfullscreen"}),
        Ask::Passkey(rid, answer) => {
            json!({"id": id, "op": "passkey", "rid": rid, "answer": answer})
        }
        Ask::Close => json!({"id": id, "op": "close"}),
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_marked_and_known_lines_are_messages() {
        assert_eq!(parse("{\"ev\":\"ready\"}"), None);
        assert_eq!(parse("@brujula nonsense"), None);
        assert_eq!(parse("@brujula {\"ev\":\"format\",\"id\":1}"), None);
        assert_eq!(
            parse("@brujula {\"ev\":\"ready\",\"widevine\":\"\"}"),
            Some(Message::Ready(String::new()))
        );
        assert_eq!(
            parse("@brujula {\"ev\":\"cursor\",\"id\":3,\"type\":\"hand\"}"),
            Some(Message::Tab(3, Event::Cursor("pointer")))
        );
    }

    #[test]
    fn a_picture_with_impossible_measures_is_refused() {
        let frame = |slot: i64, w: i64, h: i64| {
            parse(&format!(
                "@brujula {{\"ev\":\"frame\",\"id\":1,\"slot\":{slot},\"w\":{w},\"h\":{h},\"scale\":1.5}}"
            ))
        };
        assert_eq!(
            frame(1, 1920, 1080),
            Some(Message::Tab(
                1,
                Event::Frame {
                    slot: 1,
                    w: 1920,
                    h: 1080,
                    scale: 1500,
                }
            ))
        );
        for (slot, w, h) in [
            (2, 10, 10),
            (-1, 10, 10),
            (0, 0, 10),
            (0, 10, 0),
            (0, 99_999, 10),
        ] {
            assert_eq!(frame(slot, w, h), None, "{slot} {w} {h}");
        }
    }

    #[test]
    fn a_passkey_is_asked_for_by_an_origin_and_nothing_else() {
        let ask = |kind: &str, rid: &str, origin: &str| {
            parse(&format!(
                "@brujula {{\"ev\":\"passkey\",\"id\":2,\"rid\":\"{rid}\",\"type\":\"{kind}\",\"options\":\"{{}}\",\"origin\":\"{origin}\",\"top\":\"https://tv.apple.com\"}}"
            ))
        };
        let Some(Message::Tab(2, Event::Passkey(p))) =
            ask("get", "w0abcdef123", "https://idmsa.apple.com")
        else {
            panic!("a good request was refused");
        };
        assert!(!p.create);
        assert_eq!(p.origin, "https://idmsa.apple.com");
        assert_eq!(p.top, "https://tv.apple.com");
        for (kind, rid, origin) in [
            ("steal", "w0abcdef123", "https://a.example"),
            ("get", "short", "https://a.example"),
            ("get", "W0ABCDEF123", "https://a.example"),
            ("get", "w0abcdef123", "https://a.example/path"),
            ("get", "w0abcdef123", "https://user@a.example"),
            ("get", "w0abcdef123", "file://"),
            ("get", "w0abcdef123", "null"),
        ] {
            assert_eq!(ask(kind, rid, origin), None, "{kind} {rid} {origin}");
        }
        let answer = Ask::Passkey("w0abcdef123".to_owned(), json!({"err": "NotAllowedError"}));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&line(2, &answer)).unwrap(),
            json!({"id": 2, "op": "passkey", "rid": "w0abcdef123", "answer": {"err": "NotAllowedError"}})
        );
    }

    #[test]
    fn only_web_addresses_come_out_of_the_player() {
        let open = |url: &str| parse(&format!("@brujula {{\"ev\":\"open\",\"url\":\"{url}\"}}"));
        assert!(open("https://a.example/x y").is_some_and(
            |m| matches!(m, Message::Tab(0, Event::Open(u)) if u == "https://a.example/x%20y")
        ));
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "about:blank",
            "",
        ] {
            assert_eq!(open(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_a_small_png_is_an_icon() {
        let icon = |png: &str| parse(&format!("@brujula {{\"ev\":\"icon\",\"png\":\"{png}\"}}"));
        assert!(matches!(
            icon("iVBORw0KGgo="),
            Some(Message::Tab(0, Event::Icon(p))) if p.len() == 8
        ));
        assert_eq!(icon("PHN2Zz48L3N2Zz4="), None);
        assert_eq!(icon("???"), None);
        assert_eq!(icon(&"iVBORw0KGgoA".repeat(20_000)), None);
    }

    #[test]
    fn long_titles_are_cut_between_letters() {
        let title = "ñ".repeat(1000);
        let line = format!(
            "@brujula {{\"ev\":\"page\",\"id\":1,\"url\":\"https://a.example/\",\"title\":\"{title}\"}}"
        );
        let Some(Message::Tab(_, Event::Page { title, .. })) = parse(&line) else {
            panic!("not a page");
        };
        assert_eq!(title.len(), MAX_TITLE);
    }

    #[test]
    fn what_is_asked_is_one_line_whatever_the_text() {
        let text = "a\n{\"op\":\"close\"}\r\n\u{2028}";
        let line = line(4, &Ask::Text(text.to_owned()));
        assert!(!line.contains('\n') && !line.contains('\r'));
        let back: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(back["text"], text);
        assert_eq!(back["id"], 4);
    }

    #[test]
    fn the_wheel_and_the_buttons_follow_electron() {
        let held = Held {
            shift: true,
            left: true,
            ..Held::default()
        };
        let v: serde_json::Value =
            serde_json::from_str(&line(1, &Ask::Wheel(5, 6, 0.0, 53.0, false, held))).unwrap();
        assert_eq!(v["event"]["deltaY"], -53);
        assert_eq!(v["event"]["modifiers"], json!(["shift", "leftButtonDown"]));
        let v: serde_json::Value =
            serde_json::from_str(&line(1, &Ask::Button(3, true, 5, 6, 1, held))).unwrap();
        assert_eq!(v["event"]["button"], "right");
        assert_eq!(v["event"]["type"], "mouseDown");
    }

    /// Every operation this module sends has its place in the page of the player.
    #[test]
    fn the_player_knows_every_operation() {
        let js = include_str!("drm_player/embed.js");
        for op in [
            "load",
            "back",
            "forward",
            "reload",
            "size",
            "show",
            "focus",
            "mute",
            "zoom",
            "input",
            "paste",
            "edit",
            "copy",
            "unfullscreen",
        ] {
            assert!(js.contains(&format!("case '{op}'")), "{op}");
        }
        for op in ["open", "ack", "close"] {
            assert!(js.contains(&format!("o.op === '{op}'")), "{op}");
        }
        assert!(js.contains(&format!("const SLOTS = {SLOTS};")));
    }
}

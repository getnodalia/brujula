// SPDX-License-Identifier: AGPL-3.0-or-later
//! A WebDAV server (Nextcloud, ownCloud, a NAS, `rclone serve webdav`…) as the sync folder, with
//! no mount in between. This module only builds the requests and reads the answers; sending them
//! is a [`Transport`] (the browser's is in the GTK crate), so it is all tested without a network.
//!
//! The user name and an app password go in a Basic `Authorization` header, so the address must
//! be `https://` (`http://` only for this computer). Redirects are never followed: that is where
//! a password could end up on another site. Whatever the server answers is limited and checked.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use url::Url;
use zeroize::Zeroizing;

use crate::syncstore::{plain_name, Entry, Store, FOLDER, MAX_ENTRIES};

/// The longest answer to a listing that is read.
const MAX_LISTING_BYTES: usize = 2 * 1024 * 1024;
const MAX_URL: usize = 2048;
const MAX_USER: usize = 256;

/// What a server answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Sends one request and waits for the answer. An answer with a body longer than `max_body` is
/// an error, and a redirect is an answer (status 3xx), never followed.
pub trait Transport {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
        max_body: usize,
    ) -> Result<Response, String>;
}

/// Checks the address the user typed and gives it back as it will be used: with a trailing
/// slash, and without anything after the path.
pub fn parse_base(url: &str) -> Result<Url, String> {
    let url = url.trim();
    if url.len() > MAX_URL {
        return Err("la dirección es demasiado larga".to_owned());
    }
    let mut parsed = Url::parse(url).map_err(|_| "la dirección no es válida".to_owned())?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]";
    match parsed.scheme() {
        "https" => {}
        "http" if local => {}
        _ => {
            return Err(
                "usa una dirección https://: la contraseña no debe viajar sin cifrar".to_owned(),
            )
        }
    }
    if host.is_empty() {
        return Err("la dirección no tiene servidor".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("no escribas el usuario en la dirección: se pide aparte".to_owned());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("la dirección no debe llevar ? ni #".to_owned());
    }
    if !parsed.path().ends_with('/') {
        let path = format!("{}/", parsed.path());
        parsed.set_path(&path);
    }
    Ok(parsed)
}

/// A user name Basic authentication can carry.
pub fn valid_user(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= MAX_USER
        && !user.contains(':')
        && !user.chars().any(char::is_control)
}

/// What is in the way of reaching the server, in words for the user.
fn explain(status: u16) -> String {
    match status {
        401 | 403 => "el servidor rechazó el usuario o la contraseña de aplicación".to_owned(),
        301 | 302 | 303 | 307 | 308 => {
            "el servidor redirige a otra dirección: escribe la dirección final".to_owned()
        }
        404 => "la dirección no existe en el servidor".to_owned(),
        507 => "el servidor no tiene espacio".to_owned(),
        n => format!("el servidor respondió {n}"),
    }
}

/// The sync folder on a WebDAV server: `<address>/Brujula/`.
pub struct WebDav<T> {
    folder: Url,
    auth: Zeroizing<String>,
    transport: T,
}

impl<T: Transport> WebDav<T> {
    pub fn new(base: &str, user: &str, password: &str, transport: T) -> Result<Self, String> {
        if !valid_user(user) {
            return Err("el usuario no es válido".to_owned());
        }
        if password.is_empty() {
            return Err("falta la contraseña de aplicación".to_owned());
        }
        let folder = parse_base(base)?
            .join(&format!("{FOLDER}/"))
            .map_err(|_| "la dirección no es válida".to_owned())?;
        let pair = Zeroizing::new(format!("{user}:{password}"));
        let auth = Zeroizing::new(format!("Basic {}", B64.encode(pair.as_bytes())));
        Ok(Self {
            folder,
            auth,
            transport,
        })
    }

    fn file_url(&self, name: &str) -> Result<String, String> {
        if !plain_name(name) {
            return Err("nombre de archivo no válido".to_owned());
        }
        Ok(format!("{}{name}", self.folder))
    }

    fn send(
        &self,
        method: &str,
        url: &str,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
        max_body: usize,
    ) -> Result<Response, String> {
        let mut headers: Vec<(&str, &str)> = vec![("Authorization", self.auth.as_str())];
        headers.extend_from_slice(extra);
        self.transport
            .request(method, url, &headers, body, max_body)
    }

    fn propfind(&self, url: &str, depth: &str) -> Result<Response, String> {
        const BODY: &str = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getcontentlength/><d:getetag/><d:getlastmodified/><d:resourcetype/></d:prop></d:propfind>"#;
        self.send(
            "PROPFIND",
            url,
            &[("Depth", depth), ("Content-Type", "application/xml")],
            Some(BODY.as_bytes()),
            MAX_LISTING_BYTES,
        )
    }
}

impl<T: Transport> Store for WebDav<T> {
    fn exists(&self) -> Result<bool, String> {
        let answer = self.propfind(self.folder.as_str(), "0")?;
        match answer.status {
            207 | 200 => Ok(true),
            404 => Ok(false),
            n => Err(explain(n)),
        }
    }

    fn ensure(&self) -> Result<(), String> {
        if self.exists()? {
            return Ok(());
        }
        let answer = self.send("MKCOL", self.folder.as_str(), &[], None, 64 * 1024)?;
        match answer.status {
            200 | 201 | 405 => Ok(()),
            409 => Err("no existe la carpeta de esa dirección en el servidor".to_owned()),
            n => Err(explain(n)),
        }
    }

    fn list(&self) -> Result<Vec<Entry>, String> {
        let answer = self.propfind(self.folder.as_str(), "1")?;
        if answer.status != 207 {
            return Err(explain(answer.status));
        }
        parse_listing(&answer.body, &self.folder)
    }

    fn read(&self, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
        let url = self.file_url(name)?;
        let limit = usize::try_from(max).unwrap_or(usize::MAX);
        let answer = self.send("GET", &url, &[], None, limit)?;
        match answer.status {
            200 => Ok(Some(answer.body)),
            404 => Ok(None),
            n => Err(explain(n)),
        }
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let url = self.file_url(name)?;
        let answer = self.send(
            "PUT",
            &url,
            &[("Content-Type", "application/octet-stream")],
            Some(bytes),
            64 * 1024,
        )?;
        match answer.status {
            200 | 201 | 204 => Ok(()),
            n => Err(explain(n)),
        }
    }

    fn put_new(&self, name: &str, bytes: &[u8]) -> Result<bool, String> {
        let url = self.file_url(name)?;
        // Not every server honours `If-None-Match`, so look first as well.
        match self.send("HEAD", &url, &[], None, 64 * 1024)?.status {
            200 => return Ok(false),
            404 => {}
            n => return Err(explain(n)),
        }
        let answer = self.send(
            "PUT",
            &url,
            &[
                ("Content-Type", "application/octet-stream"),
                ("If-None-Match", "*"),
            ],
            Some(bytes),
            64 * 1024,
        )?;
        match answer.status {
            200 | 201 | 204 => Ok(true),
            412 => Ok(false),
            n => Err(explain(n)),
        }
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let url = self.file_url(name)?;
        let answer = self.send("DELETE", &url, &[], None, 64 * 1024)?;
        match answer.status {
            200 | 202 | 204 | 404 => Ok(()),
            n => Err(explain(n)),
        }
    }
}

/// `%41` → `A`; `None` for a broken escape or text that is not UTF-8.
fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The path of an `href` (a path, or a whole address), decoded, without a trailing slash.
fn href_path(href: &str, base: &Url) -> Option<String> {
    let joined = base.join(href.trim()).ok()?;
    // Only answers about the server we asked.
    if joined.host_str() != base.host_str()
        || joined.port_or_known_default() != base.port_or_known_default()
    {
        return None;
    }
    let decoded = percent_decode(joined.path())?;
    Some(decoded.trim_end_matches('/').to_owned())
}

/// The files in a `PROPFIND` answer about `folder` (depth 1): regular files directly inside it,
/// never the folder itself, never collections, never anything outside it.
pub fn parse_listing(xml: &[u8], folder: &Url) -> Result<Vec<Entry>, String> {
    let text = std::str::from_utf8(xml).map_err(|_| "la respuesta del servidor no es válida")?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 200_000,
        ..roxmltree::ParsingOptions::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options)
        .map_err(|_| "la respuesta del servidor no es válida".to_owned())?;
    let here = percent_decode(folder.path())
        .ok_or("la dirección no es válida")?
        .trim_end_matches('/')
        .to_owned();
    let is = |n: &roxmltree::Node, local: &str| {
        n.is_element() && n.tag_name().name() == local && n.tag_name().namespace() == Some("DAV:")
    };
    let mut found = Vec::new();
    for response in doc.descendants().filter(|n| is(n, "response")) {
        let Some(href) = response
            .children()
            .find(|n| is(n, "href"))
            .and_then(|n| n.text())
        else {
            continue;
        };
        let Some(path) = href_path(href, folder) else {
            continue;
        };
        let Some(name) = path
            .strip_prefix(&here)
            .and_then(|rest| rest.strip_prefix('/'))
        else {
            continue;
        };
        if name.contains('/') || !plain_name(name) {
            continue;
        }
        let prop = |local: &str| {
            response
                .descendants()
                .find(|n| is(n, local))
                .map(|n| (n.text().unwrap_or_default().trim().to_owned(), n))
        };
        let collection =
            prop("resourcetype").is_some_and(|(_, n)| n.children().any(|c| is(&c, "collection")));
        if collection {
            continue;
        }
        let len = prop("getcontentlength")
            .and_then(|(t, _)| t.parse::<u64>().ok())
            .unwrap_or(0);
        let version = prop("getetag")
            .map(|(t, _)| t)
            .filter(|t| !t.is_empty())
            .or_else(|| prop("getlastmodified").map(|(t, _)| t))
            .unwrap_or_default();
        found.push(Entry {
            name: name.to_owned(),
            len,
            version,
        });
        if found.len() >= MAX_ENTRIES {
            break;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    const USER: &str = "ana";

    /// An app password made at run time: a literal one reads like a hard-coded secret.
    fn secret(tag: &str) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(tag.as_bytes())
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn app() -> String {
        secret("app")
    }

    /// Method, address and headers of a request.
    type Asked = (String, String, Vec<(String, String)>);

    /// A WebDAV server in memory, as much of one as the sync needs.
    #[derive(Default)]
    struct Fake {
        files: RefCell<BTreeMap<String, Vec<u8>>>,
        folder: Cell<bool>,
        /// Everything asked, to check what was sent where.
        log: RefCell<Vec<Asked>>,
        /// Answers with this status to everything, when set.
        always: Cell<Option<u16>>,
        /// Lists with `D:` and the default namespace instead of `d:`.
        style: Cell<u8>,
        extra_listing: RefCell<String>,
        ignore_if_none_match: Cell<bool>,
    }

    impl Fake {
        fn new() -> Self {
            Self::default()
        }

        fn listing(&self) -> String {
            let p = |s: &str| match self.style.get() {
                0 => format!("d:{s}"),
                1 => format!("D:{s}"),
                _ => s.to_owned(),
            };
            let ns = match self.style.get() {
                0 => r#"xmlns:d="DAV:""#,
                1 => r#"xmlns:D="DAV:""#,
                _ => r#"xmlns="DAV:""#,
            };
            let mut out = format!(r#"<?xml version="1.0"?><{m} {ns}>"#, m = p("multistatus"));
            out += &format!(
                "<{r}><{h}>/dav/files/ana/Brujula/</{h}><{ps}><{pr}><{rt}><{c}/></{rt}></{pr}><{st}>HTTP/1.1 200 OK</{st}></{ps}></{r}>",
                r = p("response"), h = p("href"), ps = p("propstat"), pr = p("prop"),
                rt = p("resourcetype"), c = p("collection"), st = p("status")
            );
            for (name, bytes) in self.files.borrow().iter() {
                out += &format!(
                    "<{r}><{h}>/dav/files/ana/Brujula/{name}</{h}><{ps}><{pr}><{l}>{len}</{l}><{e}>&quot;{tag}&quot;</{e}><{rt}/></{pr}><{st}>HTTP/1.1 200 OK</{st}></{ps}></{r}>",
                    r = p("response"), h = p("href"), ps = p("propstat"), pr = p("prop"),
                    l = p("getcontentlength"), len = bytes.len(), e = p("getetag"),
                    tag = bytes.len() * 7 + usize::from(bytes.first().copied().unwrap_or(0)),
                    rt = p("resourcetype"), st = p("status")
                );
            }
            out += &self.extra_listing.borrow();
            out += &format!("</{}>", p("multistatus"));
            out
        }
    }

    impl Transport for &Fake {
        fn request(
            &self,
            method: &str,
            url: &str,
            headers: &[(&str, &str)],
            body: Option<&[u8]>,
            max_body: usize,
        ) -> Result<Response, String> {
            self.log.borrow_mut().push((
                method.to_owned(),
                url.to_owned(),
                headers
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ));
            let answer = |status: u16, body: Vec<u8>| {
                if body.len() > max_body {
                    return Err("respuesta demasiado grande".to_owned());
                }
                Ok(Response { status, body })
            };
            if let Some(status) = self.always.get() {
                return answer(status, Vec::new());
            }
            let expected = format!("Basic {}", B64.encode(format!("{USER}:{}", app())));
            let authorised = headers
                .iter()
                .any(|(k, v)| *k == "Authorization" && *v == expected);
            if !authorised {
                return answer(401, Vec::new());
            }
            let path = Url::parse(url).unwrap().path().to_owned();
            let dir = "/dav/files/ana/Brujula/";
            let name = path.strip_prefix(dir).unwrap_or("").to_owned();
            let at_folder = path == dir;
            match method {
                "PROPFIND" if at_folder => {
                    if !self.folder.get() {
                        return answer(404, Vec::new());
                    }
                    let depth_one = headers.iter().any(|(k, v)| *k == "Depth" && *v == "1");
                    let xml = if depth_one {
                        self.listing()
                    } else {
                        format!(
                            r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>{dir}</d:href></d:response></d:multistatus>"#
                        )
                    };
                    answer(207, xml.into_bytes())
                }
                "MKCOL" if at_folder => {
                    if self.folder.replace(true) {
                        answer(405, Vec::new())
                    } else {
                        answer(201, Vec::new())
                    }
                }
                _ if !self.folder.get() => answer(404, Vec::new()),
                "GET" => match self.files.borrow().get(&name) {
                    Some(bytes) => answer(200, bytes.clone()),
                    None => answer(404, Vec::new()),
                },
                "HEAD" => {
                    let there = self.files.borrow().contains_key(&name);
                    answer(if there { 200 } else { 404 }, Vec::new())
                }
                "PUT" => {
                    let exclusive = headers
                        .iter()
                        .any(|(k, v)| *k == "If-None-Match" && *v == "*");
                    let there = self.files.borrow().contains_key(&name);
                    if exclusive && there && !self.ignore_if_none_match.get() {
                        return answer(412, Vec::new());
                    }
                    self.files
                        .borrow_mut()
                        .insert(name, body.unwrap_or_default().to_vec());
                    answer(if there { 204 } else { 201 }, Vec::new())
                }
                "DELETE" => {
                    let had = self.files.borrow_mut().remove(&name).is_some();
                    answer(if had { 204 } else { 404 }, Vec::new())
                }
                _ => answer(405, Vec::new()),
            }
        }
    }

    fn dav(fake: &Fake) -> WebDav<&Fake> {
        WebDav::new("https://cloud.example/dav/files/ana", USER, &app(), fake).unwrap()
    }

    #[test]
    fn the_address_is_checked_before_a_password_goes_anywhere() {
        let ok = |u: &str| parse_base(u).map(|u| u.to_string());
        assert_eq!(
            ok("https://cloud.example/dav/files/ana").unwrap(),
            "https://cloud.example/dav/files/ana/"
        );
        assert!(ok("http://localhost:8080/dav").is_ok());
        assert!(ok("http://127.0.0.1/").is_ok());
        for bad in [
            "http://cloud.example/dav",
            "ftp://cloud.example/",
            "https://ana:secret@cloud.example/",
            "https://cloud.example/dav?x=1",
            "https://cloud.example/dav#x",
            "javascript:alert(1)",
            "not a url",
            "",
            &format!("https://cloud.example/{}", "a".repeat(3000)),
        ] {
            assert!(ok(bad).is_err(), "{bad}");
        }
        assert!(valid_user("ana") && valid_user("ana@example.com"));
        for bad in ["", "a:b", "a\nb", &"x".repeat(300)] {
            assert!(!valid_user(bad), "{bad:?}");
        }
        let fake = Fake::new();
        assert!(WebDav::new("https://cloud.example/", "ana", Default::default(), &fake).is_err());
    }

    #[test]
    fn a_folder_is_made_once_and_files_go_in_and_out() {
        let fake = Fake::new();
        let store = dav(&fake);
        assert_eq!(store.exists(), Ok(false));
        store.ensure().unwrap();
        store.ensure().unwrap();
        assert_eq!(store.exists(), Ok(true));
        store.put("a.brjs", b"one").unwrap();
        store.put("a.brjs", b"two!").unwrap();
        assert_eq!(store.read("a.brjs", 100).unwrap().unwrap(), b"two!");
        assert_eq!(store.read("b.brjs", 100), Ok(None));
        assert!(store.read("a.brjs", 2).is_err(), "bigger than allowed");
        assert_eq!(store.put_new("k.json", b"1"), Ok(true));
        assert_eq!(store.put_new("k.json", b"2"), Ok(false));
        assert_eq!(store.read("k.json", 100).unwrap().unwrap(), b"1");
        let listed = store.list().unwrap();
        assert_eq!(
            listed.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["a.brjs", "k.json"]
        );
        assert_eq!(listed[0].len, 4);
        assert!(!listed[0].version.is_empty());
        store.delete("a.brjs").unwrap();
        store.delete("a.brjs").unwrap();
        assert_eq!(store.read("a.brjs", 100), Ok(None));
        assert!(store.put("../x", b"x").is_err());
        assert!(store.read("a/b", 1).is_err());
    }

    #[test]
    fn a_server_that_ignores_if_none_match_still_does_not_lose_the_first_key_file() {
        let fake = Fake::new();
        fake.ignore_if_none_match.set(true);
        let store = dav(&fake);
        store.ensure().unwrap();
        assert_eq!(store.put_new("keys.json", b"first"), Ok(true));
        assert_eq!(store.put_new("keys.json", b"second"), Ok(false));
        assert_eq!(store.read("keys.json", 100).unwrap().unwrap(), b"first");
    }

    #[test]
    fn the_password_travels_only_in_the_header_and_never_in_an_address() {
        let fake = Fake::new();
        let store = dav(&fake);
        store.ensure().unwrap();
        store.put("a.brjs", b"x").unwrap();
        for (_, url, headers) in fake.log.borrow().iter() {
            assert!(!url.contains(&app()) && !url.contains('@'), "{url}");
            assert!(url.starts_with("https://cloud.example/dav/files/ana/Brujula/"));
            assert!(headers.iter().any(|(k, _)| k == "Authorization"));
        }
        // A wrong password is said in words, and nothing is written.
        let wrong = WebDav::new(
            "https://cloud.example/dav/files/ana",
            USER,
            &secret("wrong"),
            &fake,
        )
        .unwrap();
        let why = wrong.put("b.brjs", b"x").unwrap_err();
        assert!(why.contains("contraseña de aplicación"), "{why}");
        assert!(!fake.files.borrow().contains_key("b.brjs"));
    }

    #[test]
    fn redirects_are_reported_never_followed() {
        let fake = Fake::new();
        fake.always.set(Some(301));
        let why = dav(&fake).exists().unwrap_err();
        assert!(why.contains("redirige"), "{why}");
        fake.always.set(Some(507));
        assert!(dav(&fake)
            .put("a.brjs", b"x")
            .unwrap_err()
            .contains("espacio"));
        fake.always.set(Some(500));
        assert!(dav(&fake).list().unwrap_err().contains("500"));
    }

    #[test]
    fn listings_in_any_xml_style_are_read() {
        for style in 0..3 {
            let fake = Fake::new();
            fake.style.set(style);
            let store = dav(&fake);
            store.ensure().unwrap();
            store.put("one.brjs", b"abc").unwrap();
            let listed = store.list().unwrap();
            assert_eq!(listed.len(), 1, "style {style}");
            assert_eq!((listed[0].name.as_str(), listed[0].len), ("one.brjs", 3));
        }
    }

    #[test]
    fn a_hostile_listing_cannot_bring_names_from_elsewhere() {
        let fake = Fake::new();
        let store = dav(&fake);
        store.ensure().unwrap();
        store.put("good.brjs", b"abc").unwrap();
        let entry = |href: &str, extra: &str| {
            format!(
                r#"<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getcontentlength>5</d:getcontentlength>{extra}</d:prop></d:propstat></d:response>"#
            )
        };
        *fake.extra_listing.borrow_mut() = [
            // Outside the folder, up a level, deeper, encoded slashes, other hosts, odd names.
            entry("/dav/files/ana/other.brjs", ""),
            entry("/dav/files/ana/Brujula/../secret.brjs", ""),
            entry("/dav/files/ana/Brujula/sub/deep.brjs", ""),
            entry("/dav/files/ana/Brujula/a%2Fb.brjs", ""),
            entry("https://evil.example/dav/files/ana/Brujula/evil.brjs", ""),
            entry("/dav/files/ana/Brujula/with space.brjs", ""),
            entry("/dav/files/ana/Brujula/%zz.brjs", ""),
            entry("/dav/files/ana/Brujula/folder.brjs", "<d:resourcetype><d:collection/></d:resourcetype>"),
            entry("/dav/files/ana/Brujula/ok%2Ebrjs", ""),
            // Not the DAV namespace: not an answer.
            r#"<x:response xmlns:x="urn:other"><x:href>/dav/files/ana/Brujula/fake.brjs</x:href></x:response>"#.to_owned(),
        ]
        .concat();
        let names: Vec<String> = store.list().unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["good.brjs", "ok.brjs"]);
    }

    #[test]
    fn a_broken_or_hostile_xml_is_an_error_not_a_crash() {
        let folder = Url::parse("https://cloud.example/dav/Brujula/").unwrap();
        assert!(parse_listing(b"not xml", &folder).is_err());
        assert!(parse_listing(&[0xff, 0xfe, 0x00], &folder).is_err());
        let bomb = r#"<?xml version="1.0"?><!DOCTYPE lolz [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><d:multistatus xmlns:d="DAV:">&b;</d:multistatus>"#;
        assert!(parse_listing(bomb.as_bytes(), &folder).is_err(), "no DTDs");
        let many: String = (0..5000)
            .map(|i| format!("<d:response><d:href>/dav/Brujula/f{i}.brjs</d:href></d:response>"))
            .collect();
        let xml = format!(r#"<d:multistatus xmlns:d="DAV:">{many}</d:multistatus>"#);
        assert_eq!(
            parse_listing(xml.as_bytes(), &folder).unwrap().len(),
            MAX_ENTRIES
        );
    }

    #[test]
    fn two_devices_sync_through_the_server_and_a_wrong_key_reads_nothing() {
        use crate::sync::{
            self, Category, Own, Peers, Plain, Snapshot, SyncBookmark, Write, VERSION,
        };
        use crate::synckey::{DataKey, KeyFile};
        let fake = Fake::new();
        let store = dav(&fake);
        let key = DataKey::generate().unwrap();
        let text = KeyFile::wrap(&key, "una frase de prueba larga").unwrap();
        assert_eq!(sync::read_key_file_in(&store), Ok(None));
        sync::write_key_file_in(&store, &text, false).unwrap();
        assert!(
            sync::write_key_file_in(&store, &text, false).is_err(),
            "the first one stays"
        );
        assert_eq!(
            sync::read_key_file_in(&store).unwrap().as_deref(),
            Some(&*text)
        );

        let (a, b) = ("aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb");
        let mut snap = Snapshot {
            version: VERSION,
            device_id: a.into(),
            device_name: "A".into(),
            updated: 1,
            ..Snapshot::default()
        };
        snap.bookmarks = vec![SyncBookmark {
            url: "https://a.example/".into(),
            title: "A".into(),
            added: 5,
        }];
        let writes = [(
            Category::Library,
            Write::Put(Zeroizing::new(snap.part(Category::Library).to_json())),
        )];
        let own =
            |id: &'static str, key: &'static DataKey, writes: &'static [(Category, Write)]| Own {
                id,
                key,
                key_file: "",
                writes,
                plain: Plain::Delete,
                read_passwords: true,
            };
        let key: &'static DataKey = Box::leak(Box::new(key));
        let writes: &'static [(Category, Write)] = Box::leak(Box::new(writes));
        sync::exchange_in(&store, &own(a, key, writes), &mut Peers::default()).unwrap();
        assert!(fake
            .files
            .borrow()
            .keys()
            .any(|n| n == "aaaaaaaaaaaaaaaa.library.brjs"));
        let raw = fake.files.borrow()["aaaaaaaaaaaaaaaa.library.brjs"].clone();
        assert!(
            !String::from_utf8_lossy(&raw).contains("a.example"),
            "sealed"
        );

        let mut peers_b = Peers::default();
        let round = sync::exchange_in(&store, &own(b, key, &[]), &mut peers_b).unwrap();
        assert!(round.changed);
        assert_eq!(
            peers_b.snapshots()[0].bookmarks[0].url,
            "https://a.example/"
        );
        // The same again reads nothing: the server's tag has not changed.
        let reads = || {
            fake.log
                .borrow()
                .iter()
                .filter(|(m, u, _)| m == "GET" && u.ends_with(".brjs"))
                .count()
        };
        let before = reads();
        assert!(
            !sync::exchange_in(&store, &own(b, key, &[]), &mut peers_b)
                .unwrap()
                .changed
        );
        assert_eq!(reads(), before);
        // A device with another key cannot read it.
        let other: &'static DataKey = Box::leak(Box::new(DataKey::generate().unwrap()));
        let mut peers_c = Peers::default();
        sync::exchange_in(&store, &own("cccccccccccccccc", other, &[]), &mut peers_c).unwrap_err();
    }

    #[test]
    fn a_missing_parent_is_said_in_words() {
        struct Conflict;
        impl Transport for Conflict {
            fn request(
                &self,
                method: &str,
                _: &str,
                _: &[(&str, &str)],
                _: Option<&[u8]>,
                _: usize,
            ) -> Result<Response, String> {
                let status = if method == "MKCOL" { 409 } else { 404 };
                Ok(Response {
                    status,
                    body: Vec::new(),
                })
            }
        }
        let store = WebDav::new("https://cloud.example/nada", USER, &app(), Conflict).unwrap();
        let why = store.ensure().unwrap_err();
        assert!(why.contains("no existe"), "{why}");
    }
}

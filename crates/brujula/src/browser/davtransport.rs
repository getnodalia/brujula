// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sends the requests of the WebDAV sync (`brujula_core::webdav`) with libsoup. It blocks, so it
//! is only used from the worker thread of a round; certificates are checked as anywhere else and
//! a redirect is never followed.

use std::io::Read as _;

use brujula_core::webdav::{Response, Transport};
use nodalia_gtk::gtk::glib::translate::IntoGlib;
use nodalia_gtk::gtk::{gio, glib};
use soup::prelude::*;

const TIMEOUT_SECONDS: u32 = 30;

pub(super) struct SoupTransport;

impl Transport for SoupTransport {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
        max_body: usize,
    ) -> Result<Response, String> {
        let unreachable = |e: glib::Error| format!("no se pudo conectar: {e}");
        let session = soup::Session::new();
        session.set_timeout(TIMEOUT_SECONDS);
        session.set_user_agent("Brujula-sync");
        let message = soup::Message::new(method, url).map_err(|e| e.to_string())?;
        message.add_flags(soup::MessageFlags::NO_REDIRECT);
        let outgoing = message
            .request_headers()
            .ok_or_else(|| "no se pudo preparar la petición".to_owned())?;
        let mut content_type = None;
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("content-type") {
                content_type = Some(*value);
            } else {
                outgoing.append(name, value);
            }
        }
        if let Some(body) = body {
            message.set_request_body_from_bytes(content_type, Some(&glib::Bytes::from(body)));
        }
        let stream = session
            .send(&message, gio::Cancellable::NONE)
            .map_err(unreachable)?;
        let mut answer = Vec::new();
        stream
            .into_read()
            .take(u64::try_from(max_body).map_or(u64::MAX, |n| n.saturating_add(1)))
            .read_to_end(&mut answer)
            .map_err(|e| format!("no se pudo leer la respuesta: {e}"))?;
        if answer.len() > max_body {
            return Err("la respuesta del servidor es demasiado grande".to_owned());
        }
        let status = message.status().into_glib();
        Ok(Response {
            status: u16::try_from(status).unwrap_or(0),
            body: answer,
        })
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What a tab shows when its page does not load, or when the process that drew it ends. The words
//! are in `brujula_core::failure`.

use super::*;

use brujula_core::failure::{self, Why};

/// The reason in an error of the engine; `None` when nothing failed: the load was stopped, or it
/// became a download.
fn why(error: &glib::Error) -> Option<Why> {
    if error.matches(webkit6::NetworkError::Cancelled)
        || error.matches(gio::IOErrorEnum::Cancelled)
        || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange)
        || error.kind::<webkit6::MediaError>().is_some()
    {
        return None;
    }
    if !gio::NetworkMonitor::default().is_network_available() {
        return Some(Why::Offline);
    }
    Some(if error.kind::<gio::ResolverError>().is_some() {
        Why::NoSuchSite
    } else if error.matches(gio::IOErrorEnum::TimedOut) {
        Why::Slow
    } else if error.kind::<gio::IOErrorEnum>().is_some() {
        Why::NoAnswer
    } else {
        Why::Other
    })
}

fn why_certificate(errors: gio::TlsCertificateFlags) -> Why {
    if errors.contains(gio::TlsCertificateFlags::BAD_IDENTITY) {
        Why::CertificateName
    } else if errors
        .intersects(gio::TlsCertificateFlags::EXPIRED | gio::TlsCertificateFlags::NOT_ACTIVATED)
    {
        Why::CertificateDate
    } else {
        Why::Certificate
    }
}

impl Browser {
    /// Whether what a view shows is the notice of a failure, not the page of its address.
    pub(super) fn is_failure(&self, view: &WebView) -> bool {
        self.id_of(view)
            .is_some_and(|id| self.failures.borrow().contains_key(&id))
    }

    /// A load began in a view: unless it is the notice itself, what failed is left behind.
    pub(super) fn failure_over(&self, view: &WebView) {
        let Some(id) = self.id_of(view) else { return };
        if self.failure_coming.take() == Some(id) {
            return;
        }
        self.failures.borrow_mut().remove(&id);
    }

    fn show_failure(self: &Rc<Self>, view: &WebView, why: Why, url: &str, detail: &str) {
        let Some(id) = self.id_of(view) else { return };
        let html = {
            let s = self.settings.borrow();
            let theme = match s.appearance.theme {
                Theme::System => "system",
                Theme::Light => "light",
                Theme::Dark => "dark",
            };
            failure::render(why, url, detail, theme, &s.appearance.accent)
        };
        self.failures.borrow_mut().insert(id, why);
        self.failure_coming.set(Some(id));
        // The address stays, so reloading tries the page again.
        view.load_alternate_html(&html, url, None);
    }

    /// A page did not load. False leaves it to the engine, which has nothing to show either.
    pub(super) fn load_failed(
        self: &Rc<Self>,
        view: &WebView,
        url: &str,
        error: &glib::Error,
    ) -> bool {
        let Some(why) = why(error) else {
            return false;
        };
        self.show_failure(view, why, url, error.message());
        true
    }

    pub(super) fn certificate_failed(
        self: &Rc<Self>,
        view: &WebView,
        url: &str,
        errors: gio::TlsCertificateFlags,
    ) {
        self.show_failure(view, why_certificate(errors), url, &format!("{errors:?}"));
    }

    /// The process that drew a page ended. It is not started again by itself: a page that brings
    /// it down once would do it again and again.
    pub(super) fn page_crashed(
        self: &Rc<Self>,
        view: &WebView,
        reason: webkit6::WebProcessTerminationReason,
    ) {
        if reason == webkit6::WebProcessTerminationReason::TerminatedByApi {
            return;
        }
        let Some(url) = view.uri() else { return };
        self.show_failure(view, Why::Crashed, &url, &format!("{reason:?}"));
    }

    /// The network is back: the tabs that failed for the lack of it try again.
    pub(super) fn watch_network(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
            let Some(b) = this.upgrade().filter(|_| available) else {
                return;
            };
            let waiting: Vec<TabId> = b
                .failures
                .borrow()
                .iter()
                .filter(|(_, why)| **why == Why::Offline)
                .map(|(id, _)| *id)
                .collect();
            for id in waiting {
                let view = b.views.borrow().get(&id).cloned();
                if let Some(v) = view {
                    v.reload();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_a_load_is_not_a_failure() {
        let stopped = glib::Error::new(webkit6::NetworkError::Cancelled, "x");
        assert_eq!(why(&stopped), None);
        let download = glib::Error::new(
            webkit6::PolicyError::FrameLoadInterruptedByPolicyChange,
            "x",
        );
        assert_eq!(why(&download), None);
        let port = glib::Error::new(webkit6::PolicyError::CannotUseRestrictedPort, "x");
        assert!(why(&port).is_some());
    }

    #[test]
    fn a_certificate_of_another_site_says_so_first() {
        use gio::TlsCertificateFlags as F;
        assert_eq!(
            why_certificate(F::BAD_IDENTITY | F::EXPIRED),
            Why::CertificateName
        );
        assert_eq!(why_certificate(F::EXPIRED), Why::CertificateDate);
        assert_eq!(why_certificate(F::UNKNOWN_CA), Why::Certificate);
    }
}

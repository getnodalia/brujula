//! What the browser says it is to the sites it visits.
//!
//! WebKitGTK's own user agent already says Linux, but it swaps in a Macintosh one for a few
//! sites (its quirks list), and then those sites hand out Mac downloads and shortcuts. Brújula
//! runs on Linux, so it always says so, with the engine's usual tokens so that sites keep
//! recognising it as a current WebKit.
//!
//! A handful of sites refuse that: they block a WebKit on Linux, or hand it a cut-down page.
//! WebKitGTK knows many of them (`UserAgentQuirks.cpp`) and answers those with a user agent of
//! its own whatever the application set, WhatsApp Web and `outlook.office.com` among them. Its
//! list is fixed when the engine is built and misses the addresses Outlook moved to, so the ones
//! it misses are listed here and [`for_url`] picks the user agent of a page. Every other site
//! keeps hearing Linux.

pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

/// For the sites that turn away a WebKit on Linux: the same engine, on a Mac.
pub const MAC_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

/// Sites (the host or any subdomain of it) that block or break a WebKit that says Linux, and
/// that the engine's own list does not cover.
const NEEDS_MAC: &[&str] = &[
    // Outlook on the web, personal accounts and the address work accounts were moved to.
    "outlook.live.com",
    "outlook.cloud.microsoft",
    // The engine has these two; listed so that every Outlook address gets the same answer.
    "outlook.office.com",
    "outlook.office365.com",
];

/// The user agent to load `url` with: [`USER_AGENT`] unless its site is one that refuses it.
pub fn for_url(url: &str) -> &'static str {
    let Some(host) = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
    else {
        return USER_AGENT;
    };
    let host = host.trim_end_matches('.');
    let listed = |sites: &[&str]| {
        sites.iter().any(|site| {
            host == *site
                || host
                    .strip_suffix(site)
                    .is_some_and(|rest| rest.ends_with('.'))
        })
    };
    if listed(NEEDS_MAC) {
        MAC_USER_AGENT
    } else {
        USER_AGENT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_linux_and_never_mac() {
        assert!(USER_AGENT.contains("X11; Linux x86_64"));
        for word in ["Macintosh", "Mac OS", "iPhone", "Windows"] {
            assert!(!USER_AGENT.contains(word), "{word}");
        }
    }

    #[test]
    fn outlook_gets_the_one_it_accepts() {
        for url in [
            "https://outlook.live.com/mail/0/",
            "https://outlook.office.com/mail/",
            "https://outlook.office365.com/owa/",
            "https://outlook.cloud.microsoft/mail/",
            "https://OUTLOOK.live.com./",
        ] {
            assert_eq!(for_url(url), MAC_USER_AGENT, "{url}");
        }
    }

    #[test]
    fn every_other_site_hears_linux() {
        for url in [
            "https://example.org/",
            "https://www.microsoft.com/",
            "https://login.live.com/",
            "https://notoutlook.live.com/",
            "https://outlook.live.com.example.org/",
            "about:blank",
            "not an address",
            "",
        ] {
            assert_eq!(for_url(url), USER_AGENT, "{url}");
        }
    }
}

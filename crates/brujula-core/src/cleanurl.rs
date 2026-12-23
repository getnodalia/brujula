// SPDX-License-Identifier: GPL-3.0-or-later
//! Links without the tags that follow whoever opens them: what `Copiar el enlace` puts on the
//! clipboard, so that sharing a page does not share who sent it.

/// Parameters that only identify a campaign, a click or a person. Exact names, in lower case.
const TRACKERS: [&str; 26] = [
    "fbclid",
    "gclid",
    "gclsrc",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "igshid",
    "igsh",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "oly_anon_id",
    "oly_enc_id",
    "vero_id",
    "_openstat",
    "wickedid",
    "s_cid",
    "rb_clickid",
    "_branch_match_id",
    "srsltid",
];

/// Names that track on one site and mean something on others.
const ON_SITE: [(&str, &[&str]); 4] = [
    ("youtube.com", &["si", "pp", "feature"]),
    ("youtu.be", &["si", "feature"]),
    ("open.spotify.com", &["si"]),
    ("x.com", &["s", "t"]),
];

/// `url` without its trackers. Anything that is not a web address with one comes back untouched,
/// to the letter.
pub fn clean(url: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return url.to_owned();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return url.to_owned();
    }
    let Some(query) = parsed.query().map(str::to_owned) else {
        return url.to_owned();
    };
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    let on_site: &[&str] = ON_SITE
        .iter()
        .find(|(site, _)| {
            host == *site
                || host
                    .strip_suffix(site)
                    .is_some_and(|rest| rest.ends_with('.'))
        })
        .map_or(&[], |(_, names)| names);
    // The parameters are kept as they were written: decoding and encoding them again changes
    // signed addresses.
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let name = pair.split('=').next().unwrap_or_default().to_lowercase();
            !(name.starts_with("utm_")
                || TRACKERS.contains(&name.as_str())
                || on_site.contains(&name.as_str()))
        })
        .collect();
    if kept.len() == query.split('&').count() {
        return url.to_owned();
    }
    let kept = kept.join("&");
    parsed.set_query((!kept.is_empty()).then_some(kept.as_str()));
    parsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trackers_go_and_the_rest_stays_as_written() {
        assert_eq!(
            clean("https://a.test/x?id=7&utm_source=n&fbclid=z&q=a%20b#h"),
            "https://a.test/x?id=7&q=a%20b#h"
        );
        assert_eq!(clean("https://a.test/?utm_campaign=x"), "https://a.test/");
        assert_eq!(
            clean("https://www.youtube.com/watch?v=abc&si=xyz&t=30"),
            "https://www.youtube.com/watch?v=abc&t=30"
        );
    }

    #[test]
    fn names_that_mean_something_elsewhere_are_kept() {
        for url in [
            "https://a.test/?si=1&t=2&s=3",
            "https://notx.com/?s=buscar",
            "https://a.test/?sig=a%2Fb&empty=&flag",
            "mailto:a@b.test?utm_source=x",
            "no es una dirección",
        ] {
            assert_eq!(clean(url), url);
        }
    }
}

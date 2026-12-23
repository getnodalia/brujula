// SPDX-License-Identifier: GPL-3.0-or-later
//! The reading mode: the text of an article alone, in Brújula's own type. The page is asked for
//! its blocks as plain text ([`EXTRACT`]); nothing of its markup is reused, and the page made
//! from them runs no scripts.

use serde::Deserialize;

use crate::newtab::escape;

/// Longest article that is drawn, in blocks and in characters of one block.
const MAX_BLOCKS: usize = 4000;
const MAX_BLOCK: usize = 20_000;

/// Collects the article of the page as JSON (see [`Article`]). Runs in a world of its own, so the
/// page can neither see it nor answer in its place.
pub const EXTRACT: &str = r#"
(() => {
  if (document.querySelector('meta[name=brujula-reader]')) return 'reading';
  const skip = 'nav,aside,footer,form,button,script,style,noscript,template,dialog,[hidden],[aria-hidden=true],[role=navigation],[role=complementary],[role=banner],[role=dialog]';
  const text = e => (e.innerText || '').replace(/\s+/g, ' ').trim();
  const score = root => [...root.querySelectorAll('p')].reduce((n, p) => {
    if (p.closest(skip)) return n;
    const t = text(p); return t.length > 40 ? n + t.length : n;
  }, 0);
  let best = null, most = 0;
  for (const c of document.querySelectorAll('article,main,[role=main],[itemprop=articleBody],section,div')) {
    const direct = [...c.children].filter(k => k.tagName === 'P').length;
    if (!direct && !/^(ARTICLE|MAIN)$/.test(c.tagName) && !c.hasAttribute('role') && !c.hasAttribute('itemprop')) continue;
    let n = score(c);
    if (c.tagName === 'ARTICLE' || c.hasAttribute('itemprop')) n *= 1.3;
    if (n > most) { most = n; best = c; }
  }
  if (!best || most < 400) return '';
  const blocks = [], seen = new Set();
  for (const e of best.querySelectorAll('h2,h3,h4,p,li,blockquote,pre,img')) {
    if (blocks.length >= 4000) break;
    if (e.closest(skip)) continue;
    if (e.tagName === 'IMG') {
      const src = e.currentSrc || e.src;
      if (e.naturalWidth >= 200 && /^https?:/.test(src) && !seen.has(src)) {
        seen.add(src); blocks.push({kind: 'img', text: e.alt || '', src});
      }
      continue;
    }
    if (e.tagName === 'P' && e.closest('li,blockquote')) continue;
    if (e.tagName === 'LI' && e.querySelector('li')) continue;
    const t = e.tagName === 'PRE' ? (e.innerText || '').trimEnd() : text(e);
    if (t) blocks.push({kind: e.tagName.toLowerCase(), text: t, src: ''});
  }
  const h1 = best.querySelector('h1') || document.querySelector('h1');
  const by = document.querySelector('[rel=author],[itemprop=author],.byline,meta[name=author]');
  return JSON.stringify({
    title: (h1 && text(h1)) || document.title,
    byline: by ? (by.content || text(by)).slice(0, 160) : '',
    lang: document.documentElement.lang || '',
    blocks,
  });
})()
"#;

#[derive(Debug, Deserialize)]
pub struct Article {
    pub title: String,
    #[serde(default)]
    pub byline: String,
    #[serde(default)]
    pub lang: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Deserialize)]
pub struct Block {
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub src: String,
}

/// The article in what [`EXTRACT`] gave, if there was one.
pub fn parse(json: &str) -> Option<Article> {
    let article: Article = serde_json::from_str(json).ok()?;
    article
        .blocks
        .iter()
        .any(|b| b.kind == "p")
        .then_some(article)
}

/// Minutes it takes to read, at 220 words a minute.
fn minutes(article: &Article) -> usize {
    let words: usize = article
        .blocks
        .iter()
        .map(|b| b.text.split_whitespace().count())
        .sum();
    words.div_ceil(220).max(1)
}

/// The article as a page. `theme` is `system`, `light` or `dark`.
pub fn render(article: &Article, host: &str, theme: &str, accent: &str) -> String {
    let theme = match theme {
        "light" | "dark" => theme,
        _ => "system",
    };
    let accent = crate::settings::parse_hex_color(accent)
        .unwrap_or_else(|| crate::settings::ACCENT_DEFAULT.to_owned());
    let mut body = String::new();
    let mut in_list = false;
    for b in article.blocks.iter().take(MAX_BLOCKS) {
        let item = b.kind == "li";
        if item != in_list {
            body.push_str(if item { "<ul>" } else { "</ul>" });
            in_list = item;
        }
        let text: String = b.text.chars().take(MAX_BLOCK).collect();
        let text = escape(&text);
        match b.kind.as_str() {
            "img" if b.src.starts_with("https://") => body.push_str(&format!(
                r#"<img alt="{text}" src="{}" referrerpolicy="no-referrer">"#,
                escape(&b.src)
            )),
            "img" => {}
            tag @ ("h2" | "h3" | "h4" | "li" | "blockquote" | "pre") => {
                body.push_str(&format!("<{tag}>{text}</{tag}>"));
            }
            _ => body.push_str(&format!("<p>{text}</p>")),
        }
    }
    if in_list {
        body.push_str("</ul>");
    }
    let byline = if article.byline.trim().is_empty() {
        String::new()
    } else {
        format!("{} · ", escape(article.byline.trim()))
    };
    format!(
        r#"<!doctype html>
<html lang="{lang}" data-theme="{theme}"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; font-src brujula-font:; img-src https:; base-uri 'none'; form-action 'none'">
<meta name="brujula-reader" content="1"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><style>{faces}{palette}{css}</style></head>
<body style="--accent:{accent}"><article>
<header><p class="from">{host}</p><h1>{title}</h1><p class="meta">{byline}{minutes} min</p></header>
{body}
</article></body></html>
"#,
        lang = escape(&article.lang),
        title = escape(article.title.trim()),
        host = escape(host),
        minutes = minutes(article),
        faces = crate::fonts::FACES,
        palette = crate::palette::page_css(),
        css = CSS,
    )
}

const CSS: &str = "*{box-sizing:border-box}\
body{margin:0;background:var(--bg);color:var(--fg);font-size:1.2rem;line-height:1.65;-webkit-font-smoothing:antialiased}\
article{width:min(40rem,calc(100% - 3rem));margin:0 auto;padding:5rem 0 8rem}\
header{margin-bottom:2.4rem;padding-bottom:1.6rem;border-bottom:1px solid var(--line)}\
.from{margin:0 0 .7rem;font-size:.9rem;font-weight:600;color:var(--accent)}\
.meta{margin:0;font-size:.95rem;color:var(--muted)}\
h1{font-size:clamp(2rem,5vw,2.8rem);font-weight:650;letter-spacing:-.03em;line-height:1.1;margin:0 0 .9rem;text-wrap:balance}\
h2{font-size:1.55rem;font-weight:650;letter-spacing:-.02em;line-height:1.25;margin:2.4em 0 .6em}\
h3,h4{font-size:1.22rem;font-weight:650;line-height:1.3;margin:2em 0 .5em}\
p{margin:0 0 1.15em;overflow-wrap:break-word;text-wrap:pretty}\
ul{margin:0 0 1.15em;padding-left:1.3em}li{margin:.35em 0}\
blockquote{margin:1.6em 0;padding:.2em 0 .2em 1.2em;border-left:3px solid var(--line);color:var(--muted)}\
pre{overflow:auto;background:var(--chip);border-radius:.8rem;padding:1rem;font:.85em/1.5 ui-monospace,monospace}\
img{display:block;max-width:100%;height:auto;margin:2rem auto;border-radius:.9rem}\
::selection{background:color-mix(in srgb,var(--accent) 28%,transparent)}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_a_page_is_never_markup() {
        let a = parse(
            r#"{"title":"<script>t</script>","byline":"\"><b>","lang":"es\"><x","blocks":[
            {"kind":"p","text":"<img src=x onerror=alert(1)>"},
            {"kind":"li","text":"uno"},{"kind":"li","text":"dos"},
            {"kind":"script","text":"mal"},
            {"kind":"img","text":"","src":"javascript:alert(1)"},
            {"kind":"img","text":"a\"b","src":"https://a.test/x.png\"onload=\"x"}]}"#,
        )
        .unwrap();
        let html = render(&a, "a.test", "dark", "#2563eb");
        assert!(!html.contains("<script") && !html.contains("<img src=x"));
        assert!(!html.contains("javascript:") && !html.contains("\"onload=\""));
        assert!(html.contains("<ul><li>uno</li><li>dos</li></ul>"));
        assert!(html.contains("<p>mal</p>") && html.contains("data-theme=\"dark\""));
    }

    #[test]
    fn a_page_without_text_is_no_article() {
        assert!(parse("").is_none());
        assert!(parse(r#"{"title":"x","blocks":[]}"#).is_none());
        assert!(parse(r#"{"title":"x","blocks":[{"kind":"img","src":"https://a"}]}"#).is_none());
    }
}

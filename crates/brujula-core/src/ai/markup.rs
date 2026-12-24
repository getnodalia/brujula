//! The little Markdown models write, turned into runs of text for the panel to draw: bold, code,
//! lists, headings and links. Anything else is shown as typed: nothing in an answer is read as
//! markup, and only `http`/`https` links are linked.

/// A run of an answer in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub code: bool,
    /// Where it leads: only `http` and `https`.
    pub link: Option<String>,
}

#[derive(Default)]
struct Runs(Vec<Span>);

impl Runs {
    /// Adds text, to the last run when it is in the same style.
    fn push(&mut self, text: &str, bold: bool, code: bool, link: Option<&str>) {
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        if text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(last)
                if last.bold == bold && last.code == code && last.link.as_deref() == link =>
            {
                last.text.push_str(&text);
            }
            _ => self.0.push(Span {
                text,
                bold,
                code,
                link: link.map(str::to_owned),
            }),
        }
    }
}

/// A link a run may carry: web only, no spaces.
fn safe_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2000
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Plain text with bare addresses linked.
fn plain(out: &mut Runs, text: &str, bold: bool) {
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        let (head, tail) = rest.split_at(i);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | ')' | ']'))
            .unwrap_or(tail.len());
        let candidate = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if safe_url(candidate) {
            out.push(head, bold, false, None);
            out.push(candidate, bold, false, Some(candidate));
            rest = &tail[candidate.len()..];
        } else {
            out.push(&rest[..i + 4], bold, false, None);
            rest = &rest[i + 4..];
        }
    }
    out.push(rest, bold, false, None);
}

/// One line: `**bold**`, `` `code` `` and `[text](url)`.
fn inline(out: &mut Runs, line: &str, bold: bool) {
    let mut rest = line;
    while !rest.is_empty() {
        // The nearest opener decides what comes next.
        let next = ["**", "`", "["]
            .iter()
            .filter_map(|m| rest.find(m).map(|i| (i, *m)))
            .min_by_key(|(i, _)| *i);
        let Some((i, marker)) = next else {
            plain(out, rest, bold);
            break;
        };
        plain(out, &rest[..i], bold);
        let after = &rest[i + marker.len()..];
        match marker {
            "**" => match after.find("**") {
                Some(j) if j > 0 => {
                    plain(out, &after[..j], true);
                    rest = &after[j + 2..];
                }
                _ => {
                    out.push("**", bold, false, None);
                    rest = after;
                }
            },
            "`" => match after.find('`') {
                Some(j) if j > 0 => {
                    out.push(&after[..j], bold, true, None);
                    rest = &after[j + 1..];
                }
                _ => {
                    out.push("`", bold, false, None);
                    rest = after;
                }
            },
            _ => {
                let link = after.find("](").and_then(|j| {
                    let url_end = after[j + 2..].find(')')?;
                    Some((j, j + 2 + url_end))
                });
                match link {
                    Some((j, end))
                        if safe_url(&after[j + 2..end]) && !after[..j].contains('\n') =>
                    {
                        out.push(&after[..j], bold, false, Some(&after[j + 2..end]));
                        rest = &after[end + 1..];
                    }
                    _ => {
                        out.push("[", bold, false, None);
                        rest = after;
                    }
                }
            }
        }
    }
}

/// The whole answer as runs of text, line breaks and all.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = Runs::default();
    let mut in_code = false;
    let mut first = true;
    for line in text.trim().lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if !std::mem::take(&mut first) {
            out.push("\n", false, false, None);
        }
        if in_code {
            out.push(line, false, true, None);
        } else if let Some(h) = trimmed.strip_prefix('#') {
            inline(&mut out, h.trim_start_matches('#').trim(), true);
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            let indent = " ".repeat((line.len() - trimmed.len()).min(8));
            out.push(&format!("{indent}• "), false, false, None);
            inline(&mut out, item, false);
        } else {
            inline(&mut out, line, false);
        }
    }
    out.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Span {
        Span {
            text: text.to_owned(),
            ..Default::default()
        }
    }

    fn bold(text: &str) -> Span {
        Span {
            bold: true,
            ..run(text)
        }
    }

    fn code(text: &str) -> Span {
        Span {
            code: true,
            ..run(text)
        }
    }

    fn link(text: &str, url: &str) -> Span {
        Span {
            link: Some(url.to_owned()),
            ..run(text)
        }
    }

    #[test]
    fn markup_is_only_text() {
        let typed = "<b onclick=x>hola</b> & <span foreground='red'>";
        assert_eq!(spans(typed), [run(typed)]);
        assert_eq!(spans("a\u{7}b\u{1b}[0m"), [run("ab[0m")]);
    }

    #[test]
    fn the_usual_markdown_is_styled() {
        assert_eq!(
            spans("**hola** `x < y`"),
            [bold("hola"), run(" "), code("x < y")]
        );
        assert_eq!(
            spans("# Título\n- uno\n* dos"),
            [bold("Título"), run("\n• uno\n• dos")]
        );
        assert_eq!(spans("```\nlet a = 1;\n```"), [code("let a = 1;")]);
        assert_eq!(spans("**sin cerrar"), [run("**sin cerrar")]);
        assert_eq!(spans("a [b"), [run("a [b")]);
    }

    #[test]
    fn only_web_links_are_linked() {
        assert_eq!(
            spans("[Ver](https://a.example/x?y=1&z=2)"),
            [link("Ver", "https://a.example/x?y=1&z=2")]
        );
        for bad in [
            "[x](javascript:alert(1))",
            "[x](file:///etc/passwd)",
            "[x](brujula://settings)",
            "[x](ftp://a.example/)",
        ] {
            assert!(spans(bad).iter().all(|s| s.link.is_none()), "{bad}");
        }
        assert_eq!(
            spans("mira https://a.example/p, gracias"),
            [
                run("mira "),
                link("https://a.example/p", "https://a.example/p"),
                run(", gracias")
            ]
        );
        assert!(spans("http es un protocolo")
            .iter()
            .all(|s| s.link.is_none()));
    }
}

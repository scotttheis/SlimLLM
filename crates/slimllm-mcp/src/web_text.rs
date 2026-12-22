//! Text helpers for the internet tools: HTML to readable text, DuckDuckGo result pages,
//! HTML entities and URL percent-coding. Hand-written on purpose (no HTML parser crate):
//! the output only has to be readable for a model, not a faithful DOM.

use reqwest::Url;

/// One search result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

/// Elements whose content is never text for a reader.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "svg", "template", "iframe", "canvas", "head",
];

/// Elements that start a new line.
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "br",
    "li",
    "ul",
    "ol",
    "tr",
    "table",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "main",
    "aside",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "blockquote",
    "dd",
    "dt",
    "dl",
    "form",
    "figure",
    "figcaption",
    "hr",
    "td",
    "th",
];

/// The `<title>` of a page, if it has one.
pub fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let title = collapse_spaces(&decode_entities(&html[start..end]));
    (!title.is_empty()).then_some(title)
}

/// Readable text of an HTML page. Links become `[text](url)` (resolved against `base`) so a
/// model can follow them; headings get `#` marks and list items a `- `.
pub fn html_to_text(html: &str, base: Option<&Url>) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    // Text and href of the link being read, if any.
    let mut link: Option<(usize, Option<String>)> = None;
    // Inside <pre>, line breaks are kept; elsewhere they are spaces, as in a browser.
    let mut pre = 0usize;
    let text = |raw: &str, pre: usize| {
        let decoded = decode_entities(raw);
        if pre > 0 {
            decoded
        } else {
            decoded.replace(['\n', '\r', '\t'], " ")
        }
    };
    let mut i = 0;
    while i < html.len() {
        let Some(offset) = html[i..].find('<') else {
            out.push_str(&text(&html[i..], pre));
            break;
        };
        out.push_str(&text(&html[i..i + offset], pre));
        i += offset;
        if lower[i..].starts_with("<!--") {
            i = lower[i..].find("-->").map_or(html.len(), |e| i + e + 3);
            continue;
        }
        let Some(close) = html[i..].find('>') else {
            break;
        };
        let tag = &html[i + 1..i + close];
        i += close + 1;
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if !closing && SKIPPED.contains(&name.as_str()) {
            let end_tag = format!("</{name}");
            i = match lower[i..].find(&end_tag) {
                Some(e) => i + e + lower[i + e..].find('>').map_or(0, |g| g + 1),
                None => html.len(),
            };
            continue;
        }
        match (name.as_str(), closing) {
            ("a", false) => {
                let href = attribute(tag, "href").and_then(|h| absolute_url(&h, base));
                link = Some((out.len(), href));
            }
            ("a", true) => {
                if let Some((start, Some(href))) = link.take() {
                    let text = collapse_spaces(&out[start..]);
                    out.truncate(start);
                    if text.is_empty() {
                        continue;
                    }
                    out.push_str(&format!("[{text}]({href})"));
                }
            }
            ("li", false) => out.push_str("\n- "),
            // The next item starts its own line; a newline here would leave a blank one.
            ("li", true) => {}
            ("pre", closing) => {
                pre = if closing {
                    pre.saturating_sub(1)
                } else {
                    pre + 1
                };
                out.push('\n');
            }
            (h, false)
                if h.len() == 2 && h.starts_with('h') && h.as_bytes()[1].is_ascii_digit() =>
            {
                let level = usize::from(h.as_bytes()[1] - b'0');
                out.push_str(&format!("\n\n{} ", "#".repeat(level)));
            }
            ("td" | "th", _) => out.push_str(" | "),
            (block, _) if BLOCKS.contains(&block) => out.push('\n'),
            _ => {}
        }
    }
    tidy(&out)
}

/// The value of an attribute in a tag's inner text (`a href="x" class=y`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name) {
        let start = from + at;
        from = start + name.len();
        let before_ok = start == 0 || lower.as_bytes()[start - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let value_at = tag.len() - rest.len() + 1;
        let value = tag[value_at..].trim_start();
        let text = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
            _ => value
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        };
        return Some(decode_entities(text));
    }
    None
}

/// An absolute http(s) URL for a link, or `None` for anchors, `javascript:` and the like.
fn absolute_url(href: &str, base: Option<&Url>) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let url = match base {
        Some(base) => base.join(href).ok()?,
        None => Url::parse(href).ok()?,
    };
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// Spaces collapsed inside lines, blank lines limited to one, ends trimmed.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    // `#` marks of a heading whose text starts on a later line.
    let mut heading = String::new();
    for line in text.lines() {
        let mut line = collapse_spaces(line);
        if line.is_empty() || line == "|" || line == "-" {
            blank += 1;
            continue;
        }
        if line.chars().all(|c| c == '#') {
            heading = line;
            continue;
        }
        if !heading.is_empty() {
            line = format!("{} {line}", std::mem::take(&mut heading));
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(&line);
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Named and numeric HTML entities (the common ones; unknown ones stay as written).
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[..rest.len().min(12)].find(';');
        let decoded = end.and_then(|end| {
            let entity = &rest[1..end];
            let ch = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "copy" => Some('©'),
                "rsquo" | "lsquo" => Some('\''),
                "rdquo" | "ldquo" => Some('"'),
                _ => entity.strip_prefix('#').and_then(|n| {
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => n.parse().ok(),
                    };
                    code.and_then(char::from_u32)
                }),
            };
            ch.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `%XX` and `+` decoding of a URL query value.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(high), Some(low)) => {
                    out.push((high * 16 + low) as u8);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Results from a DuckDuckGo HTML page (`html.duckduckgo.com/html/`). Ads are skipped.
pub fn parse_duckduckgo(html: &str) -> Vec<SearchHit> {
    let mut hits = Vec::new();
    let parts: Vec<&str> = html.split("class=\"result__a\"").collect();
    for part in parts.iter().skip(1) {
        let Some(tag_end) = part.find('>') else {
            continue;
        };
        let Some(href) = attribute(&part[..tag_end], "href") else {
            continue;
        };
        let url = result_url(&href);
        if url.contains("duckduckgo.com/y.js") || !url.starts_with("http") {
            continue;
        }
        let title_end = part[tag_end..]
            .find("</a>")
            .map_or(part.len(), |e| tag_end + e);
        let title = collapse_spaces(&html_to_text(&part[tag_end + 1..title_end], None));
        let snippet = part
            .find("class=\"result__snippet\"")
            .and_then(|at| {
                let start = at + part[at..].find('>')? + 1;
                let end = start + part[start..].find("</a>")?;
                Some(collapse_spaces(&html_to_text(&part[start..end], None)))
            })
            .unwrap_or_default();
        hits.push(SearchHit {
            title,
            url,
            snippet,
        });
    }
    hits
}

/// DuckDuckGo wraps result links as `//duckduckgo.com/l/?uddg=<encoded url>&rut=...`.
fn result_url(href: &str) -> String {
    if let Some(at) = href.find("uddg=") {
        let value = href[at + 5..].split('&').next().unwrap_or("");
        return percent_decode(value);
    }
    match href.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => href.to_owned(),
    }
}

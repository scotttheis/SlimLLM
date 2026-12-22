//! Turns a streamed chat answer into text that is pleasant to hear (the design notes §3).
//!
//! Two steps. [`CodeFilter`] works on the raw stream, one character at a time: it drops fenced
//! code blocks (saying "Code omitted." once per block) and the markers at the start of lines
//! (`#`, `-`, `*`, `+`, `>`). [`clean_sentence`] then cleans one finished sentence: links keep
//! their text, bare web addresses become just the host, and emphasis, backticks, tags and
//! table bars disappear. Tool calls, tool results, resources and server prompts never get this
//! far: the speaker only accepts assistant text (see `speaker::SpeechKind`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Start,
    Body,
    /// The rest of a fence line (the language name) is dropped.
    Skip,
}

#[derive(Debug)]
pub struct CodeFilter {
    in_fence: bool,
    line: Line,
    hold: String,
    out: String,
}

impl Default for CodeFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeFilter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            in_fence: false,
            line: Line::Start,
            hold: String::new(),
            out: String::new(),
        }
    }

    /// Feeds more of the answer and returns the text that is safe to speak so far.
    pub fn push(&mut self, text: &str) -> String {
        for c in text.chars().filter(|c| *c != '\r') {
            self.step(c);
        }
        std::mem::take(&mut self.out)
    }

    /// The end of the answer. An unclosed code block stays omitted.
    pub fn finish(&mut self) -> String {
        if self.line == Line::Start && !self.in_fence && !is_fence_run(&self.hold) {
            let rest = std::mem::take(&mut self.hold);
            self.out.push_str(&rest);
        }
        self.hold.clear();
        self.line = Line::Start;
        self.in_fence = false;
        std::mem::take(&mut self.out)
    }

    fn text_out(&mut self, text: &str) {
        if !self.in_fence {
            self.out.push_str(text);
        }
    }

    fn step(&mut self, c: char) {
        match self.line {
            Line::Body => {
                if c == '\n' {
                    self.text_out("\n");
                    self.line = Line::Start;
                } else {
                    let mut buf = [0; 4];
                    self.text_out(c.encode_utf8(&mut buf));
                }
            }
            Line::Skip => {
                if c == '\n' {
                    self.line = Line::Start;
                }
            }
            Line::Start => self.step_line_start(c),
        }
    }

    fn step_line_start(&mut self, c: char) {
        if c == '\n' {
            let held = std::mem::take(&mut self.hold);
            self.text_out(&held);
            self.text_out("\n");
            return;
        }
        let marker = self.hold.trim_start().to_string();
        if (c == ' ' || c == '\t') && marker.is_empty() {
            self.hold.push(c);
            return;
        }
        if (c == '`' || c == '~') && (marker.is_empty() || marker.chars().all(|h| h == c)) {
            self.hold.push(c);
            if marker.chars().count() + 1 >= 3 {
                self.hold.clear();
                if !self.in_fence {
                    self.out.push_str("Code omitted.\n");
                }
                self.in_fence = !self.in_fence;
                self.line = Line::Skip;
            }
            return;
        }
        if !self.in_fence {
            if marker.is_empty() && matches!(c, '#' | '>' | '-' | '*' | '+') {
                self.hold.push(c);
                return;
            }
            if marker.starts_with('#') && marker.chars().all(|h| h == '#') && c == '#' {
                self.hold.push(c);
                return;
            }
            let is_marker = !marker.is_empty()
                && (marker.chars().all(|h| h == '#')
                    || (marker.chars().count() == 1 && "->*+".contains(&marker)));
            if is_marker && c == ' ' {
                self.hold.clear();
                self.line = Line::Body;
                return;
            }
        }
        let held = std::mem::take(&mut self.hold);
        self.text_out(&held);
        let mut buf = [0; 4];
        self.text_out(c.encode_utf8(&mut buf));
        self.line = Line::Body;
    }
}

fn is_fence_run(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.chars().all(|c| c == '`' || c == '~')
}

/// Cleans one sentence for speaking. Returns an empty string when nothing speakable is left.
#[must_use]
pub fn clean_sentence(text: &str) -> String {
    let no_links = strip_links(text);
    let plain = strip_marks(&no_links);
    let words: Vec<&str> = plain
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .collect();
    words.join(" ")
}

/// `[text](url)` becomes `text`; `![alt](url)` becomes `alt`.
fn strip_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let image = chars[i] == '!' && chars.get(i + 1) == Some(&'[');
        let start = if image { i + 1 } else { i };
        if chars[start] == '['
            && let Some(close) = chars[start..].iter().position(|c| *c == ']')
            && chars.get(start + close + 1) == Some(&'(')
            && let Some(end) = chars[start + close + 2..].iter().position(|c| *c == ')')
        {
            let close = start + close;
            out.extend(&chars[start + 1..close]);
            i = close + 2 + end + 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_word_char(c: Option<&char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

fn strip_marks(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev = i.checked_sub(1).and_then(|p| chars.get(p));
        let next = chars.get(i + 1);
        if let Some(skip) = url_host(&chars[i..], prev, &mut out) {
            i += skip;
            continue;
        }
        match c {
            '`' | '|' => out.push(if c == '|' { ' ' } else { '\0' }),
            '*' | '_' | '~' => {
                let doubled = next == Some(&c);
                let inside_word = is_word_char(prev) && is_word_char(next);
                if doubled {
                    i += 1;
                } else if inside_word && c != '~' {
                    out.push(c);
                }
            }
            '<' => {
                if let Some(end) = tag_end(&chars[i..]) {
                    i += end;
                    continue;
                }
                out.push(c);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out.replace('\0', "")
}

/// If a web address starts here, pushes its host and returns how many characters it used.
fn url_host(rest: &[char], prev: Option<&char>, out: &mut String) -> Option<usize> {
    if is_word_char(prev) {
        return None;
    }
    let text: String = rest.iter().take(8).collect();
    let scheme = if text.starts_with("https://") {
        8
    } else if text.starts_with("http://") {
        7
    } else {
        return None;
    };
    let mut end = scheme;
    while end < rest.len() && !rest[end].is_whitespace() && !matches!(rest[end], ')' | ']' | '>') {
        end += 1;
    }
    while end > scheme
        && matches!(
            rest[end - 1],
            '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\''
        )
    {
        end -= 1;
    }
    let address: String = rest[scheme..end].iter().collect();
    let host = address
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    let host = host.strip_prefix("www.").unwrap_or(host);
    out.push_str(host);
    Some(end)
}

/// Length of an HTML-looking tag such as `<b>` or `</div>`, if one starts here.
fn tag_end(rest: &[char]) -> Option<usize> {
    let second = rest.get(1)?;
    if !(second.is_ascii_alphabetic() || *second == '/' || *second == '!') {
        return None;
    }
    let close = rest.iter().take(200).position(|c| *c == '>')?;
    Some(close + 1)
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;

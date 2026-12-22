//! Convert clipboard HTML into readable blocks without losing plain-text fallback lines.

use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// Convert HTML paragraphs, headings, and list items into blank-line-separated blocks.
/// Source whitespace collapses within blocks; explicit `<br>` elements retain newlines.
#[must_use]
pub fn html_to_text(html: &str) -> String {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let mut text = Text::default();
    visit(&dom.document, &mut text);
    text.finish_block();
    text.blocks.join("\n\n")
}

/// Prefer readable HTML, falling back to the plain string without changing any lines.
#[must_use]
pub fn paste_to_text(html: Option<&str>, plain: &str) -> String {
    if let Some(html) = html {
        let text = html_to_text(html);
        if !text.trim().is_empty() {
            return text;
        }
    }
    plain.to_owned()
}

#[derive(Default)]
struct Text {
    blocks: Vec<String>,
    current: String,
    pending_space: bool,
}

impl Text {
    fn append(&mut self, text: &str) {
        for character in text.chars() {
            if character.is_whitespace() {
                self.pending_space = true;
            } else {
                if self.pending_space && !self.current.is_empty() && !self.current.ends_with('\n') {
                    self.current.push(' ');
                }
                self.pending_space = false;
                self.current.push(character);
            }
        }
    }

    fn line_break(&mut self) {
        self.pending_space = false;
        self.current.push('\n');
    }

    fn finish_block(&mut self) {
        let block = self.current.trim();
        if !block.is_empty() {
            self.blocks.push(block.to_owned());
        }
        self.current.clear();
        self.pending_space = false;
    }
}

fn visit(node: &Handle, text: &mut Text) {
    let mut block = false;
    match &node.data {
        NodeData::Text { contents } => text.append(&contents.borrow()),
        NodeData::Element { name, .. } => {
            let name = name.local.as_ref();
            if matches!(name, "head" | "script" | "style") {
                return;
            }
            if name == "br" {
                text.line_break();
                return;
            }
            block = matches!(name, "p" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
            if block {
                text.finish_block();
            }
        }
        _ => {}
    }
    for child in node.children.borrow().iter() {
        visit(child, text);
    }
    if block {
        text.finish_block();
    }
}

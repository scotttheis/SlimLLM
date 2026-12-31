//! Feelings in a conversation: the model writes a tag such as `[hungry]` into its reply; the
//! tag is taken out before anybody reads or hears it, and the character acts it out.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use slimllm_core::feelings::tag;
use slimllm_core::gestures::NAMES;

use crate::state::{ChatLine, GuiState, Role};

/// A longer text in brackets is no tag.
const LONGEST: usize = 24;
/// A mood shows at least this long before the next one of the same reply.
const SHOWN: Duration = Duration::from_millis(2800);
/// More than these are not kept for later.
const MOST: usize = 3;

/// Takes the tags out of a text that arrives in pieces.
#[derive(Debug, Default)]
pub(crate) struct Tags {
    /// The beginning of what may be a tag.
    held: String,
    /// Something was written already.
    begun: bool,
    /// The space after a tag goes too.
    trim: bool,
}

impl Tags {
    /// The text to show of this piece, and the tags that came with it.
    fn take(&mut self, piece: &str, last: bool) -> (String, Vec<&'static str>) {
        self.held.push_str(piece);
        let (mut out, mut found) = (String::new(), Vec::new());
        while let Some(open) = self.held.find('[') {
            let before: String = self.held.drain(..open).collect();
            self.write(&mut out, &before);
            let inside: String = self.held.chars().skip(1).take(LONGEST + 1).collect();
            let word = |c: char| c.is_ascii_alphabetic() || " -_".contains(c);
            let end = inside.find(|c| !word(c));
            let closed = end.filter(|end| *end > 0 && inside[*end..].starts_with(']'));
            let Some(end) = closed else {
                if end.is_none() && inside.chars().count() <= LONGEST && !last {
                    return (out, found);
                }
                self.held.remove(0);
                self.write(&mut out, "[");
                continue;
            };
            let known = tag(&inside[..end]);
            let after = self.held[end + 2..].chars().next();
            if known.is_none() && !self.begun && after.is_none() && !last {
                // It could still be a link.
                return (out, found);
            }
            // A reply that starts with an unknown tag had one made up.
            if known.is_some() || (!self.begun && after != Some('(')) {
                self.held.drain(..end + 2);
                self.trim = true;
                found.extend(known);
            } else {
                self.held.remove(0);
                self.write(&mut out, "[");
            }
        }
        let rest = std::mem::take(&mut self.held);
        self.write(&mut out, &rest);
        (out, found)
    }

    fn write(&mut self, out: &mut String, mut text: &str) {
        if self.trim {
            text = if self.begun {
                text.strip_prefix(' ').unwrap_or(text)
            } else {
                text.trim_start()
            };
        }
        if !text.is_empty() {
            self.trim = false;
            self.begun |= !text.trim().is_empty();
            out.push_str(text);
        }
    }
}

/// What the character is still to feel, and what it feels.
#[derive(Debug, Default)]
pub(crate) struct Feels {
    next: VecDeque<&'static str>,
    since: Option<Instant>,
    /// The motion that plays came from a reply, so the next one may take its place.
    own: bool,
}

impl Feels {
    pub fn add(&mut self, name: &'static str) {
        if self.next.len() < MOST {
            self.next.push_back(name);
        }
    }

    /// A new reply begins.
    fn clear(&mut self) {
        self.next.clear();
    }

    /// Somebody chose a motion: it is not cut short.
    pub fn asked(&mut self) {
        self.own = false;
        self.next.clear();
    }

    /// What to begin now; `plays`: a motion is playing.
    pub fn now(&mut self, plays: bool, now: Instant) -> Option<&'static str> {
        if plays && !self.own {
            self.next.clear();
        }
        let shown = |since: Instant| now.duration_since(since) >= SHOWN;
        if plays && !self.since.is_none_or(shown) {
            return None;
        }
        let name = self.next.pop_front()?;
        self.since = Some(now);
        self.own = true;
        Some(name)
    }
}

impl GuiState {
    /// Before a request: tags count in replies whose model may move the character.
    pub(crate) fn feels_begin(&mut self) {
        self.reply_tags = self.avatar_moves().map(|_| Tags::default());
        self.avatar_view.feels.clear();
    }

    /// A piece of the reply without its tags. `last`: no more comes.
    pub(crate) fn feel(&mut self, piece: &str, last: bool) -> String {
        let Some(tags) = &mut self.reply_tags else {
            return piece.to_owned();
        };
        let (text, found) = tags.take(piece, last);
        if !found.is_empty() {
            self.avatar_view.gestures.spoken_for(self.streaming);
        }
        for name in found {
            if let Some(line) = self.lines.last_mut().filter(|l| l.role == Role::Assistant) {
                line.feel.get_or_insert(name);
            }
            if NAMES.contains(&name) {
                self.avatar_view.gestures.reply(name);
            } else {
                self.avatar_view.feels.add(name);
            }
        }
        text
    }

    /// The end of the reply: what was held back is text after all.
    pub(crate) fn feel_end(&mut self) {
        let rest = self.feel("", true);
        if rest.is_empty() {
            return;
        }
        #[cfg(feature = "voice")]
        self.voice_speak_delta(&rest);
        if let Some(line) = self.lines.last_mut().filter(|l| l.role == Role::Assistant) {
            line.text.push_str(&rest);
        }
    }

    /// Lines made again from what the model wrote.
    pub(crate) fn without_tags(&self, lines: &mut [ChatLine]) {
        if self.reply_tags.is_none() {
            return;
        }
        for line in lines.iter_mut().filter(|l| l.role == Role::Assistant) {
            let (text, found) = Tags::default().take(&line.text, true);
            line.text = text;
            line.feel = found.first().copied();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pieces: &[&str]) -> (String, Vec<&'static str>) {
        let mut tags = Tags::default();
        let (mut text, mut all) = (String::new(), Vec::new());
        for piece in pieces.iter().copied().chain([""]).enumerate() {
            let (out, found) = tags.take(piece.1, piece.0 == pieces.len());
            text += &out;
            all.extend(found);
        }
        (text, all)
    }

    #[test]
    fn tags_leave_the_text_and_everything_else_stays() {
        for (pieces, text, tags) in [
            (
                &["[hun", "gry]", " A burger!"][..],
                "A burger!",
                &["hungry"][..],
            ),
            (&["Ha! [laughing] So good."], "Ha! So good.", &["laughing"]),
            (&["[Twinkling] Hello"], "Hello", &[]),
            (
                &["[a link", "](http://x) here"],
                "[a link](http://x) here",
                &[],
            ),
            (
                &["- [x] done, see [1] and [note]"],
                "- [x] done, see [1] and [note]",
                &[],
            ),
            (&["let a = b[i", "ndex"], "let a = b[index", &[]),
            (&["\n[fake innocence]\n\nMe?"], "Me?", &["fake-innocence"]),
            (
                &["caf\u{e9} [\u{e9}t\u{e9}] ["],
                "caf\u{e9} [\u{e9}t\u{e9}] [",
                &[],
            ),
        ] {
            let read = read(pieces);
            assert_eq!(read.0.trim_start(), text);
            assert_eq!(read.1, tags, "{text}");
        }
    }

    #[test]
    fn moods_take_turns_and_leave_what_was_asked_for_alone() {
        let (mut feels, start) = (Feels::default(), Instant::now());
        feels.add("happy");
        feels.add("sad");
        assert_eq!(feels.now(false, start), Some("happy"));
        assert_eq!(feels.now(true, start + SHOWN / 2), None);
        assert_eq!(feels.now(true, start + SHOWN), Some("sad"));
        feels.asked();
        feels.add("happy");
        assert_eq!(feels.now(true, start + SHOWN * 9), None);
        assert_eq!(feels.now(false, start + SHOWN * 9), None);
    }

    #[test]
    fn a_reply_is_shown_without_its_tag_and_sent_back_with_it() {
        use slimllm_core::chat::{Finish, StreamEvent};

        use crate::state::Reply;

        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("Someone.vrm");
        std::fs::write(&file, b"x").expect("written");
        let mut state = crate::view::tests::state();
        state.select_tool(crate::state::Tool::Assistant);
        state.switches.data_dir = Some(folder.path().to_path_buf());
        state.avatar.show_once(&file.to_string_lossy());
        assert!(state.avatar_moves().is_some());
        state.input = "I had a burger".into();
        let Some(crate::state::Action::Send(out)) = state.submit() else {
            panic!("no request");
        };
        let told = |m: &slimllm_core::chat::WireMessage| m.content.contains("[hungry]");
        assert!(out.request.messages.iter().any(told), "it is told how");
        let id = state.streaming.expect("a request");
        for piece in ["[hun", "gry] Oh", ", tasty!"] {
            state.on_reply(id, Reply::Event(StreamEvent::Content(piece.into())));
        }
        state.on_reply(id, Reply::Event(StreamEvent::Done(Finish::default())));
        let last = state.lines.last().expect("a line");
        assert_eq!(last.text, "Oh, tasty!");
        assert_eq!(state.avatar_view.feels.next, ["hungry"]);
        let sent = state.history();
        assert_eq!(
            sent.last().expect("a message").content,
            "[hungry] Oh, tasty!"
        );
    }
}

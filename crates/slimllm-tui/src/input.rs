//! Editing the message box: selecting (keys or mouse), deleting, copy, cut and paste,
//! and mouse selection of chat text (mouse capture turns off the console's own).

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::app::{Action, App};

/// Rows the mouse wheel scrolls per notch.
const WHEEL_ROWS: usize = 3;

/// A mouse selection in the chat area, in screen cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatSelection {
    pub from: Position,
    pub to: Position,
}

impl ChatSelection {
    /// The two ends in reading order.
    pub(crate) fn ordered(self) -> (Position, Position) {
        if (self.from.y, self.from.x) <= (self.to.y, self.to.x) {
            (self.from, self.to)
        } else {
            (self.to, self.from)
        }
    }
}

/// Where the last draw put things, to turn mouse positions into text positions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Areas {
    pub chat: Rect,
    /// Inside the message box's border.
    pub input: Rect,
    /// First input character shown (long messages scroll sideways).
    pub first: usize,
}

/// What a mouse drag is selecting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    Input,
    Chat,
}

impl App {
    /// The selected characters of the input, as `start..end`.
    pub(crate) fn selection(&self) -> Option<(usize, usize)> {
        let len = self.input_len();
        let anchor = self.anchor?.min(len);
        let cursor = self.cursor.min(len);
        (anchor != cursor).then(|| (anchor.min(cursor), anchor.max(cursor)))
    }

    fn byte_of(&self, index: usize) -> usize {
        self.input
            .char_indices()
            .nth(index)
            .map_or(self.input.len(), |(i, _)| i)
    }

    fn remove_range(&mut self, start: usize, end: usize) {
        let range = self.byte_of(start)..self.byte_of(end);
        self.input.replace_range(range, "");
        self.cursor = start;
        self.anchor = None;
        self.slash_selected = 0;
    }

    /// Removes the selected text; `false` when nothing is selected.
    pub(crate) fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.remove_range(start, end);
        true
    }

    /// Types or pastes `text` at the cursor, replacing the selection.
    pub(crate) fn insert_text(&mut self, text: &str) {
        self.delete_selection();
        // The box is one line: pasted line breaks must not send half a message.
        let text: String = text
            .trim_end_matches(['\r', '\n'])
            .replace("\r\n", "\n")
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let at = self.byte_of(self.cursor);
        self.input.insert_str(at, &text);
        self.cursor += text.chars().count();
        self.slash_selected = 0;
    }

    pub(crate) fn clear_input(&mut self) {
        self.remove_range(0, self.input_len());
    }

    pub(crate) fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.input_len();
    }

    /// Moves the cursor; with `select` (Shift held) the text passed over is selected.
    pub(crate) fn move_cursor(&mut self, to: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = to.min(self.input_len());
    }

    /// The start of the word before the cursor.
    pub(crate) fn word_left(&self) -> usize {
        let chars: Vec<char> = self.input.chars().collect();
        let mut at = self.cursor.min(chars.len());
        while at > 0 && chars[at - 1].is_whitespace() {
            at -= 1;
        }
        while at > 0 && !chars[at - 1].is_whitespace() {
            at -= 1;
        }
        at
    }

    /// The start of the next word.
    pub(crate) fn word_right(&self) -> usize {
        let chars: Vec<char> = self.input.chars().collect();
        let mut at = self.cursor.min(chars.len());
        while at < chars.len() && !chars[at].is_whitespace() {
            at += 1;
        }
        while at < chars.len() && chars[at].is_whitespace() {
            at += 1;
        }
        at
    }

    pub(crate) fn delete_word(&mut self, forward: bool) {
        if self.delete_selection() {
            return;
        }
        let (start, end) = if forward {
            (self.cursor, self.word_right())
        } else {
            (self.word_left(), self.cursor)
        };
        self.remove_range(start, end);
    }

    /// Cursor movement and word deletion with Shift or Ctrl; `None` for other keys.
    pub(crate) fn edit_key(&mut self, code: KeyCode, ctrl: bool, shift: bool) -> Option<Action> {
        let to = match code {
            KeyCode::Left if ctrl => self.word_left(),
            KeyCode::Right if ctrl => self.word_right(),
            // Without Shift, an arrow first drops the selection at that end.
            KeyCode::Left => match self.selection() {
                Some((start, _)) if !shift => start,
                _ => self.cursor.saturating_sub(1),
            },
            KeyCode::Right => match self.selection() {
                Some((_, end)) if !shift => end,
                _ => self.cursor + 1,
            },
            KeyCode::Home => 0,
            KeyCode::End => self.input_len(),
            KeyCode::Backspace if ctrl => {
                self.delete_word(false);
                return Some(Action::None);
            }
            KeyCode::Delete if ctrl => {
                self.delete_word(true);
                return Some(Action::None);
            }
            _ => return None,
        };
        self.move_cursor(to, shift);
        Some(Action::None)
    }

    pub(crate) fn selected_input(&self) -> Option<String> {
        let (start, end) = self.selection()?;
        Some(self.input[self.byte_of(start)..self.byte_of(end)].to_owned())
    }

    /// Ctrl-C copies a selection; without one it stops the answer or quits.
    pub(crate) fn copy_or_stop(&mut self) -> Action {
        if let Some(text) = self.selected_input() {
            return Action::Copy(text);
        }
        if self.chat_selection.take().is_some() {
            return match self.copied_chat.get_mut().take() {
                Some(text) => Action::Copy(text),
                None => Action::None,
            };
        }
        self.stop_or_quit()
    }

    pub(crate) fn cut(&mut self) -> Action {
        let Some(text) = self.selected_input() else {
            return Action::None;
        };
        self.delete_selection();
        Action::Copy(text)
    }

    /// Esc: stop the answer; else drop the selection; else empty the box; else quit.
    pub(crate) fn escape(&mut self) -> Action {
        if self.streaming.is_some() {
            return Action::Cancel;
        }
        if self.chat_selection.take().is_some() || self.selection().is_some() {
            self.anchor = None;
            return Action::None;
        }
        if self.input.is_empty() {
            return Action::Quit;
        }
        self.clear_input();
        Action::None
    }

    /// The input position under a mouse column (clamped to the box).
    fn input_at(&self, column: u16) -> usize {
        let areas = self.areas.get();
        let offset = if column < areas.input.x {
            // Dragging past the left edge scrolls back one character at a time.
            return areas.first.saturating_sub(1);
        } else {
            usize::from(column.min(areas.input.right()) - areas.input.x)
        };
        (areas.first + offset).min(self.input_len())
    }

    /// Whether a popup is open (the mouse then only scrolls).
    fn popup_open(&self) -> bool {
        self.picker.is_some()
            || self.chat_list.is_some()
            || self.preset_screen.is_some()
            || self.help.is_some()
            || self.pick.is_some()
            || self.tools.screen.is_some()
            || self.tools.approval.is_some()
            || self.server_requests.active.is_some()
    }

    pub fn handle_mouse(&mut self, event: MouseEvent) -> Action {
        let areas = self.areas.get();
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::ScrollUp => {
                let max = self.view.get().max_scroll;
                self.scroll_back = (self.scroll_back + WHEEL_ROWS).min(max);
                self.chat_selection = None;
            }
            MouseEventKind::ScrollDown => {
                self.scroll_back = self.scroll_back.saturating_sub(WHEEL_ROWS);
                self.chat_selection = None;
            }
            _ if self.popup_open() => {}
            MouseEventKind::Down(MouseButton::Left) => {
                self.chat_selection = None;
                self.anchor = None;
                self.drag = None;
                if areas.input.contains(at) {
                    self.cursor = self.input_at(event.column);
                    self.anchor = Some(self.cursor);
                    self.drag = Some(Drag::Input);
                } else if areas.chat.contains(at) {
                    self.chat_selection = Some(ChatSelection { from: at, to: at });
                    self.drag = Some(Drag::Chat);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => match self.drag {
                Some(Drag::Input) => self.cursor = self.input_at(event.column),
                Some(Drag::Chat) => {
                    let last_x = areas.chat.right().saturating_sub(1);
                    let last_y = areas.chat.bottom().saturating_sub(1);
                    if let Some(selection) = self.chat_selection.as_mut() {
                        selection.to = Position::new(
                            event.column.clamp(areas.chat.x, last_x.max(areas.chat.x)),
                            event.row.clamp(areas.chat.y, last_y.max(areas.chat.y)),
                        );
                    }
                }
                None => {}
            },
            MouseEventKind::Up(MouseButton::Left) => {
                if self.drag.take() == Some(Drag::Chat) {
                    // A plain click selects nothing.
                    if self.chat_selection.is_some_and(|s| s.from == s.to) {
                        self.chat_selection = None;
                    }
                    // Copy as soon as the drag ends, like the console's own selection.
                    if self.chat_selection.is_some()
                        && let Some(text) = self.copied_chat.get_mut().clone()
                    {
                        return Action::Copy(text);
                    }
                }
            }
            // Right click pastes, as in the console.
            MouseEventKind::Down(MouseButton::Right) => return Action::Paste,
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;

//! `/` commands: typing `/` in the message box opens a drop-down of commands; Up/Down
//! select, Tab completes, Enter runs, Esc closes.

use crossterm::event::KeyCode;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::app::{Action, App, ChatsAction, Picker, PresetScreen, Role};

struct Entry {
    name: &'static str,
    /// Shown after the name; commands with an argument are completed, not run, by Enter.
    argument: &'static str,
    help: &'static str,
}

const fn entry(name: &'static str, argument: &'static str, help: &'static str) -> Entry {
    Entry {
        name,
        argument,
        help,
    }
}

const ENTRIES: [Entry; 11] = [
    entry("/clear", "", "Start a new chat with an empty context"),
    entry("/context", "", "Show how full the context is"),
    entry("/compact", "", "Shorten the context to a summary"),
    entry("/context clear", "", "Empty the context (same as /clear)"),
    entry(
        "/cd",
        " <folder>",
        "Change the working folder (full access)",
    ),
    entry("/model", "", "Choose the model"),
    entry("/chats", "", "Saved chats: resume, rename, delete"),
    entry("/prompts", "", "System prompts"),
    entry("/tools", "", "MCP servers and tools"),
    entry("/help", "", "Keys and commands"),
    entry("/exit", "", "Close"),
];

fn matches(input: &str) -> Vec<&'static Entry> {
    if !input.starts_with('/') {
        return Vec::new();
    }
    ENTRIES
        .iter()
        .filter(|e| e.name.starts_with(input))
        .collect()
}

impl App {
    /// The drop-down is showing.
    pub(crate) fn slash_open(&self) -> bool {
        !matches(&self.input).is_empty()
    }

    /// A key while the drop-down shows; `None` lets the input box handle it.
    pub(crate) fn slash_key(&mut self, code: KeyCode) -> Option<Action> {
        let found = matches(&self.input);
        let last = found.len().checked_sub(1)?;
        let selected = self.slash_selected.min(last);
        match code {
            KeyCode::Up => self.slash_selected = selected.saturating_sub(1),
            KeyCode::Down => self.slash_selected = (selected + 1).min(last),
            KeyCode::Tab => self.set_input(format!("{} ", found[selected].name).trim_end()),
            KeyCode::Esc if self.streaming.is_none() => self.set_input(""),
            KeyCode::Enter if !found[selected].argument.is_empty() => {
                self.set_input(&format!("{} ", found[selected].name));
            }
            KeyCode::Enter => {
                let name = found[selected].name;
                self.set_input("");
                return Some(self.command(name));
            }
            _ => return None,
        }
        Some(Action::None)
    }

    fn set_input(&mut self, text: &str) {
        text.clone_into(&mut self.input);
        self.cursor = self.input_len();
        self.anchor = None;
        self.slash_selected = 0;
    }

    /// Runs a typed command line such as `/cd C:\Projects`.
    pub(crate) fn command(&mut self, line: &str) -> Action {
        let line = line.trim();
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let busy = self.streaming.is_some();
        match (name, rest) {
            ("/clear", "") | ("/context", "clear") if !busy => self.start_new_chat(),
            ("/clear" | "/compact", "") | ("/context", "clear") | ("/cd", _) if busy => {
                self.push(Role::Info, "Wait for the answer or press Esc first.");
            }
            ("/context", "") => return Action::ShowContext,
            ("/compact", "") if !busy => return self.start_compact(),
            ("/cd", folder) => return Action::ChangeDir(folder.to_owned()),
            ("/model", "") => {
                self.picker = Some(Picker::default());
                return Action::FetchModels;
            }
            ("/chats", "") => {
                self.chat_list = Some(Default::default());
                return Action::Chats(ChatsAction::List);
            }
            ("/prompts", "") => self.preset_screen = Some(PresetScreen::default()),
            ("/tools", "") => {
                self.tools.screen = Some(0);
                return Action::FetchMcp;
            }
            ("/help", "") => {
                let list: Vec<String> = ENTRIES
                    .iter()
                    .map(|e| format!("{}{}  -  {}", e.name, e.argument, e.help))
                    .collect();
                self.push(Role::Info, list.join("\n"));
                self.help = Some(0);
            }
            ("/exit", "") => return Action::Quit,
            _ => self.push(
                Role::Info,
                format!("Unknown command '{line}'. Type / to see the commands."),
            ),
        }
        Action::None
    }
}

/// The drop-down, just above the message box.
pub(crate) fn draw(frame: &mut Frame, app: &App, chat: Rect) {
    let found = matches(&app.input);
    if found.is_empty() {
        return;
    }
    let rows = u16::try_from(found.len()).unwrap_or(u16::MAX);
    let height = rows.saturating_add(2).min(chat.height);
    let area = Rect {
        x: chat.x,
        y: chat.y + chat.height - height,
        width: chat.width.min(64),
        height,
    };
    let selected = app.slash_selected.min(found.len() - 1);
    // Keep the selected row visible in a short window.
    let visible = usize::from(height.saturating_sub(2)).max(1);
    let first = (selected + 1).saturating_sub(visible);
    let lines: Vec<Line> = found
        .iter()
        .enumerate()
        .skip(first)
        .map(|(i, e)| {
            let text = format!(" {:<18}{}", format!("{}{}", e.name, e.argument), e.help);
            let style = if i == selected {
                Style::new()
                    .bg(Color::Cyan)
                    .fg(Color::Black)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new()
            };
            Line::styled(text, style)
        })
        .collect();
    let block = Block::new()
        .borders(Borders::ALL)
        .title(" Commands (Up/Down, Enter) ");
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
#[path = "slash_tests.rs"]
mod tests;

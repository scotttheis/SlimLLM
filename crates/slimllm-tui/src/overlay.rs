//! Overlays drawn over the chat area: the model picker (Ctrl-O) and the chat list (Ctrl-L).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{App, ChatListScreen, Picker, PresetScreen};
use crate::chatlist::ListMode;
use crate::presetscreen::Tab;

/// Model list over the chat area: id, router status, and a mark on the chosen model.
pub fn draw_picker(frame: &mut Frame, app: &App, picker: &Picker, area: Rect) {
    let block = Block::new()
        .borders(Borders::ALL)
        .title(" Models (Enter choose, Esc close, r reload) ");
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let Some(models) = &picker.models else {
        frame.render_widget(
            Paragraph::new("Loading the model list...").block(block),
            area,
        );
        return;
    };
    if let Some(error) = &picker.error {
        let text = format!("Cannot list models: {error}");
        let paragraph = Paragraph::new(text).wrap(Wrap { trim: false });
        frame.render_widget(paragraph.block(block), area);
        return;
    }
    if models.is_empty() {
        let text = "The server lists no models; put .gguf files in models_dir.";
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    }
    let items: Vec<ListItem> = models
        .iter()
        .map(|model| {
            let mark = if app.settings.model.as_deref() == Some(model.id.as_str()) {
                "*"
            } else {
                " "
            };
            let status = model.status.as_deref().unwrap_or("-");
            ListItem::new(format!("{mark} {}  [{status}]", model.id))
        })
        .collect();
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(picker.selected));
    frame.render_stateful_widget(list, area, &mut state);
}

/// Saved chats over the chat area, newest first, with a "New chat" row on top.
pub fn draw_chat_list(frame: &mut Frame, app: &App, screen: &ChatListScreen, area: Rect) {
    let help = match &screen.mode {
        ListMode::Browse => " Chats (Enter open, n new, r rename, d delete, Esc close) ".to_owned(),
        ListMode::Rename(title) => format!(" New title: {title}_ (Enter save, Esc cancel) "),
        ListMode::ConfirmDelete => " Delete this chat? y = yes, any other key = no ".to_owned(),
    };
    let block = Block::new().borders(Borders::ALL).title(help);
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let Some(list) = &screen.list else {
        let text = screen.error.as_deref().unwrap_or("Reading saved chats...");
        frame.render_widget(Paragraph::new(text).block(block), area);
        return;
    };
    let mut items = vec![ListItem::new("+ New chat")];
    for chat in &list.chats {
        let mark = if chat.id == app.chat.id { "*" } else { " " };
        // `2026-11-09T21:15:00Z` -> `2026-11-09 21:15`
        let when = chat
            .updated
            .get(..16)
            .unwrap_or(&chat.updated)
            .replace('T', " ");
        let model = chat.model.as_deref().unwrap_or("-");
        items.push(ListItem::new(format!(
            "{mark} {}  ({} messages, {model}, {when} UTC)",
            chat.title, chat.message_count
        )));
    }
    let notes: Vec<&str> = screen
        .error
        .iter()
        .map(String::as_str)
        .chain(list.problems.iter().map(String::as_str))
        .collect();
    let [rows, notes_area] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(u16::try_from(notes.len()).unwrap_or(0).min(3)),
    ])
    .areas(block.inner(area));
    frame.render_widget(block, area);
    let list_widget = List::new(items)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(screen.selected));
    frame.render_stateful_widget(list_widget, rows, &mut state);
    let notes = Paragraph::new(notes.join("\n")).wrap(Wrap { trim: false });
    frame.render_widget(notes, notes_area);
}

/// Presets and system prompts (Ctrl-P): a list per tab, or the edit form.
pub fn draw_presets(frame: &mut Frame, app: &App, screen: &PresetScreen, area: Rect) {
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let tab_name = match screen.tab {
        Tab::Presets => "Sampler presets",
        Tab::Prompts => "System prompts",
    };
    if let Some(form) = &screen.form {
        let block = Block::new().borders(Borders::ALL).title(format!(
            " {tab_name}: edit (Up/Down field, Enter save, Esc cancel) "
        ));
        let mut lines: Vec<Line> = form
            .fields
            .iter()
            .enumerate()
            .map(|(i, (label, value))| {
                let cursor = if i == form.field { "_" } else { "" };
                let line = Line::from(format!("{label:>22}: {value}{cursor}"));
                if i == form.field {
                    line.style(Style::new().add_modifier(Modifier::REVERSED))
                } else {
                    line
                }
            })
            .collect();
        if let Some(error) = &screen.error {
            lines.push(Line::default());
            lines.push(Line::from(error.clone()));
        }
        let form = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block);
        frame.render_widget(form, area);
        return;
    }
    let help = if screen.confirm_delete {
        " Delete this entry? y = yes, any other key = no ".to_owned()
    } else {
        format!(" {tab_name} (Tab switch, Enter use, e edit, n new, d delete, Esc close) ")
    };
    let block = Block::new().borders(Borders::ALL).title(help);
    let mut items = vec![ListItem::new("  (none)")];
    match screen.tab {
        Tab::Presets => items.extend(app.presets.presets.iter().map(|p| {
            let mark = mark(app.chat.preset.as_deref() == Some(p.name.as_str()));
            let params = serde_json::Value::Object(p.params()).to_string();
            ListItem::new(format!("{mark} {}  {params}", p.name))
        })),
        Tab::Prompts => items.extend(app.presets.system_prompts.iter().map(|p| {
            let mark = mark(app.chat.system_prompt.as_deref() == Some(p.prompt.as_str()));
            ListItem::new(format!("{mark} {}  {}", p.name, p.description))
        })),
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [rows, note] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
    let list = List::new(items)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(screen.selected));
    frame.render_stateful_widget(list, rows, &mut state);
    if let Some(error) = &screen.error {
        frame.render_widget(Paragraph::new(error.as_str()), note);
    }
}

fn mark(active: bool) -> &'static str {
    if active { "*" } else { " " }
}

/// Key help (`?` or F1): the binding table, scrolled by Up/Down.
pub fn draw_help(frame: &mut Frame, scroll: usize, area: Rect) {
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .title(" Keys (Up/Down scroll, Esc close) ");
    let lines = crate::keys::help_lines();
    let height = usize::from(block.inner(area).height);
    let top = scroll.min(lines.len().saturating_sub(height));
    let text: Vec<Line> = lines.into_iter().skip(top).map(Line::from).collect();
    frame.render_widget(Paragraph::new(text).block(block), area);
}

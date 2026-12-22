//! Drawing: chat area, input box and status bar.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use slimllm_mcp::client::ServerStatus;

use crate::app::{App, ChatView, Role};
use crate::input::{Areas, ChatSelection};
use crate::{overlay, tool_views};

pub fn draw(frame: &mut Frame, app: &App) {
    let [chat, input, status] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(3),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    draw_chat(frame, app, chat);
    // Before any popup is drawn over the chat, so only chat text is copied.
    let selected = app
        .chat_selection
        .map(|selection| highlight(frame, selection, chat));
    app.copied_chat.replace(selected);
    draw_input(frame, app, input, chat);
    crate::slash::draw(frame, app, chat);
    frame.render_widget(Paragraph::new(status_line(app)), status);
    if let Some(picker) = &app.picker {
        overlay::draw_picker(frame, app, picker, chat);
    }
    if let Some(screen) = &app.chat_list {
        overlay::draw_chat_list(frame, app, screen, chat);
    }
    if let Some(screen) = &app.preset_screen {
        overlay::draw_presets(frame, app, screen, chat);
    }
    if let Some(scroll) = app.help {
        overlay::draw_help(frame, scroll, chat);
    }
    if let Some(selected) = app.tools.screen {
        tool_views::draw_mcp(frame, app, selected, chat);
    }
    if let Some(pick) = &app.pick {
        tool_views::draw_pick(frame, pick, chat);
    }
    if let Some(prompt) = &app.tools.approval {
        tool_views::draw_approval(frame, prompt, chat);
    }
    if let Some(active) = &app.server_requests.active {
        crate::server_requests::draw(frame, app, active, chat);
    }
}

fn draw_chat(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = Vec::new();
    for (i, line) in app.lines.iter().enumerate() {
        if let Some(block) = &line.tool {
            lines.extend(tool_views::tool_block_lines(block, app.tools.expanded));
            lines.push(Line::default());
            continue;
        }
        let last = i + 1 == app.lines.len();
        // A turn that only called tools has no text; its calls are shown as blocks.
        if line.role == Role::Assistant
            && line.text.is_empty()
            && !(last && app.streaming.is_some())
        {
            continue;
        }
        let (label, style) = match line.role {
            Role::User => ("You", Style::new().fg(Color::Cyan)),
            Role::Assistant => ("AI", Style::new().fg(Color::Green)),
            Role::Info => ("--", Style::new().fg(Color::DarkGray)),
            Role::Tool => ("Tool", Style::new().fg(Color::Magenta)),
        };
        let label = Span::styled(label, style.add_modifier(Modifier::BOLD));
        lines.push(Line::from(label));
        lines.extend(text_lines(&line.text));
        let answering = app.streaming.is_some() && i + 1 == app.lines.len();
        if answering && line.text.is_empty() {
            lines.push(Line::styled("...", Style::new().fg(Color::DarkGray)));
        }
        lines.push(Line::default());
    }
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    // Show the newest text at the bottom unless the user scrolled up.
    let total = paragraph.line_count(area.width);
    let height = usize::from(area.height);
    let bottom = total.saturating_sub(height);
    app.view.set(ChatView {
        height,
        max_scroll: bottom,
    });
    let top = bottom.saturating_sub(app.scroll_back);
    let top = u16::try_from(top).unwrap_or(u16::MAX);
    frame.render_widget(paragraph.scroll((top, 0)), area);
}

/// Highlights the mouse selection in the chat and returns its text (rows as shown).
fn highlight(frame: &mut Frame, selection: ChatSelection, area: Rect) -> String {
    let (from, to) = selection.ordered();
    let right = area.right().saturating_sub(1);
    let bottom = area.bottom().saturating_sub(1);
    let buffer = frame.buffer_mut();
    let mut rows = Vec::new();
    for y in from.y..=to.y.min(bottom) {
        let first = if y == from.y { from.x } else { area.x };
        let last = if y == to.y { to.x.min(right) } else { right };
        let mut row = String::new();
        let mut covered = 0;
        for x in first..=last {
            let cell = &mut buffer[(x, y)];
            // The cells after a wide character hold nothing of their own.
            if covered == 0 {
                row.push_str(cell.symbol());
                covered = Line::raw(cell.symbol()).width().max(1);
            }
            covered -= 1;
            cell.modifier.insert(Modifier::REVERSED);
        }
        rows.push(row.trim_end().to_owned());
    }
    rows.join("\n")
}

/// Message text as lines; lines inside ``` fences are indented and coloured.
fn text_lines(text: &str) -> Vec<Line<'static>> {
    let fence = Style::new().fg(Color::DarkGray);
    let code = Style::new().fg(Color::Yellow);
    let mut in_code = false;
    text.lines()
        .map(|line| {
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
                Line::styled(line.to_owned(), fence)
            } else if in_code {
                Line::styled(format!("    {line}"), code)
            } else {
                Line::raw(line.to_owned())
            }
        })
        .collect()
}

fn draw_input(frame: &mut Frame, app: &App, area: Rect, chat: Rect) {
    let title = if app.streaming.is_some() {
        " Message (Enter adds) "
    } else {
        " Message (Enter sends) "
    };
    let block = Block::new().borders(Borders::ALL).title(title);
    let inner = block.inner(area);
    // Scroll sideways, only as far as needed to keep the cursor visible.
    let width = usize::from(inner.width.max(1));
    let first = app
        .areas
        .get()
        .first
        .min(app.cursor)
        .max((app.cursor + 1).saturating_sub(width));
    app.areas.set(Areas {
        chat,
        input: inner,
        first,
    });
    let selected = app.selection();
    let visible: Vec<Span> = app
        .input
        .chars()
        .enumerate()
        .skip(first)
        .take(width)
        .map(|(i, c)| {
            let style = if selected.is_some_and(|(start, end)| (start..end).contains(&i)) {
                Style::new().add_modifier(Modifier::REVERSED)
            } else {
                Style::new()
            };
            Span::styled(c.to_string(), style)
        })
        .collect();
    frame.render_widget(Paragraph::new(Line::from(visible)).block(block), area);
    let x = inner.x + u16::try_from(app.cursor - first).unwrap_or(0);
    frame.set_cursor_position(Position::new(x, inner.y));
}

pub fn status_line(app: &App) -> Line<'static> {
    let model = app
        .settings
        .model
        .as_deref()
        .unwrap_or("(auto: first request picks one)");
    let loading = app.model_status.as_deref() == Some("loading");
    let state = match (
        app.streaming.is_some(),
        loading,
        !app.pending_interjections.is_empty() || !app.after_reply.is_empty(),
    ) {
        (true, _, true) => "adding message... Esc cancels",
        (true, true, false) => "loading model... Enter adds; Esc cancels",
        (true, false, false) => "answering... Enter adds; Esc cancels",
        (false, _, _) => "? keys, Esc quit",
    };
    let model = if loading {
        format!("{model} (loading)")
    } else {
        model.to_owned()
    };
    let speed = app
        .tokens_per_sec
        .map_or_else(|| "-".to_owned(), |t| format!("{t:.1}"));
    let key = if app.settings.api_key.is_some() {
        " (key)"
    } else {
        ""
    };
    let system = if app.chat.system_prompt.is_some() {
        " +system"
    } else {
        ""
    };
    let context = app
        .context
        .map_or_else(String::new, |c| format!(" | {}", c.short()));
    Line::from(format!(
        " {state}{context} | tok/s {speed} | model {model}{system}{} | server {}{key}",
        mcp_status(app),
        app.settings.base_url
    ))
    .style(Style::new().bg(Color::DarkGray).fg(Color::White))
}

/// ` | mcp 2/3 ok, 7 tools` when `[[mcp]]` servers are configured.
fn mcp_status(app: &App) -> String {
    let tools = &app.tools;
    if !tools.configured {
        return String::new();
    }
    if !tools.started {
        return " | mcp starting".into();
    }
    let enabled = tools
        .servers
        .iter()
        .filter(|s| s.status != ServerStatus::Disabled);
    let total = enabled.clone().count();
    let idle = enabled
        .clone()
        .filter(|s| s.status == ServerStatus::Idle)
        .count();
    if total > 0 && idle == total {
        return format!(" | mcp {total} apps");
    }
    let ready = enabled.filter(|s| s.status == ServerStatus::Ready).count();
    format!(" | mcp {ready}/{total} ok, {} tools", tools.enabled_count())
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use slimllm_core::client::ClientSettings;

    use super::*;

    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    fn app() -> App {
        App::new(ClientSettings {
            base_url: "http://127.0.0.1:8080".into(),
            api_key: Some("sl-x".into()),
            model: Some("chimera".into()),
        })
    }

    #[test]
    fn layout_shows_chat_input_and_status() {
        let mut app = app();
        app.push(Role::User, "hello there");
        app.push(Role::Assistant, "general");
        app.input = "draft".into();
        app.cursor = 5;
        app.tokens_per_sec = Some(42.25);
        let rows = screen(&app, 120, 14);
        let text = rows.join("\n");
        assert!(
            text.contains("hello there") && text.contains("general"),
            "{text}"
        );
        assert!(rows[10].contains("Message"), "{text}");
        assert!(rows[11].contains("draft"), "{text}");
        let status = &rows[13];
        for part in ["http://127.0.0.1:8080 (key)", "model chimera", "tok/s 42.2"] {
            assert!(status.contains(part), "{part} missing in {status}");
        }
    }

    #[test]
    fn newest_text_stays_visible_and_scroll_back_moves_up() {
        let mut app = app();
        for i in 0..30 {
            app.push(Role::Assistant, format!("line {i}"));
        }
        let text = screen(&app, 40, 16).join("\n");
        assert!(
            text.contains("line 29") && !text.contains("line 0\n"),
            "{text}"
        );
        app.scroll_back = 1000;
        let text = screen(&app, 40, 16).join("\n");
        assert!(
            text.contains("line 0") && !text.contains("line 29"),
            "{text}"
        );
    }

    #[test]
    fn long_input_scrolls_to_keep_the_cursor_visible() {
        let mut app = app();
        app.input = "a".repeat(100) + "END";
        app.cursor = 103;
        let rows = screen(&app, 30, 8);
        assert!(rows[5].contains("END"), "{rows:?}");
    }

    #[test]
    fn code_blocks_are_indented_and_streaming_is_shown() {
        let mut app = app();
        app.push(Role::Assistant, "Try:\n```rust\nlet x = 1;\n```\ndone");
        app.streaming = Some(1);
        let rows = screen(&app, 60, 14);
        assert!(
            rows.iter().any(|r| r.starts_with("    let x = 1;")),
            "{rows:?}"
        );
        assert!(rows.iter().any(|r| r.starts_with("done")), "{rows:?}");
        assert!(rows[13].contains("Esc cancels"), "{}", rows[13]);
    }

    #[test]
    fn picker_and_loading_status_are_drawn() {
        use slimllm_core::engine::ModelEntry;
        let mut app = app();
        app.picker = Some(crate::app::Picker {
            models: Some(vec![
                ModelEntry {
                    id: "chimera".into(),
                    status: Some("loaded".into()),
                    size_bytes: None,
                },
                ModelEntry {
                    id: "darkidol".into(),
                    status: Some("unloaded".into()),
                    size_bytes: None,
                },
            ]),
            error: None,
            selected: 1,
        });
        app.model_status = Some("loading".into());
        app.streaming = Some(1);
        let rows = screen(&app, 70, 14);
        let text = rows.join(
            "
",
        );
        assert!(text.contains("Models (Enter choose"), "{text}");
        assert!(text.contains("* chimera  [loaded]"), "{text}");
        assert!(
            text.contains("> ") && text.contains("darkidol  [unloaded]"),
            "{text}"
        );
        assert!(
            rows[13].contains("loading model...") && rows[13].contains("chimera (l"),
            "{}",
            rows[13]
        );
    }

    #[test]
    fn help_lists_the_key_table() {
        let mut app = app();
        app.help = Some(0);
        let text = screen(&app, 100, 30).join(
            "
",
        );
        assert!(text.contains("Keys (Up/Down scroll"), "{text}");
        assert!(
            text.contains("Ctrl-O") && text.contains("Choose the model"),
            "{text}"
        );
        app.help = Some(1000);
        let text = screen(&app, 100, 30).join(
            "
",
        );
        assert!(text.contains("Delete questions"), "{text}");
    }
}

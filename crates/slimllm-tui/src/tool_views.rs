//! Drawing for MCP tools (task 6.8): tool-call blocks in the chat, the MCP screen (Ctrl-T)
//! and the approval modal. Tool output is untrusted text: it is shown, never acted on.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use slimllm_mcp::client::ServerStatus;

use crate::app::{App, ApprovalPrompt, AttachPicker, PickKind, ToolBlock};
use crate::attach::PickItem;

/// Longest result preview in a collapsed block.
const PREVIEW: usize = 80;

/// A tool call in the chat: one line collapsed, arguments and the whole result expanded.
pub fn tool_block_lines(block: &ToolBlock, expanded: bool) -> Vec<Line<'static>> {
    let label = Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(Color::DarkGray);
    let time = block
        .elapsed
        .map_or_else(String::new, |t| format!(" ({:.1} s)", t.as_secs_f64()));
    let state = match (&block.result, block.is_error) {
        (None, _) => Span::styled(" running...", Style::new().fg(Color::Yellow)),
        (Some(_), true) => Span::styled(" failed", Style::new().fg(Color::Red)),
        (Some(_), false) => Span::styled(" done", Style::new().fg(Color::Green)),
    };
    let mut lines = vec![Line::from(vec![
        Span::styled("Tool ", label),
        Span::raw(block.name.clone()),
        state,
        Span::styled(time, dim),
        Span::styled(
            if expanded {
                ""
            } else {
                "  (Ctrl-E shows details)"
            },
            dim,
        ),
    ])];
    if let Some(progress) = &block.progress
        && block.result.is_none()
    {
        lines.push(Line::styled(format!("  progress: {progress}"), dim));
    }
    let result = block.result.as_deref().unwrap_or("");
    if expanded {
        lines.push(Line::styled(
            format!("  arguments: {}", block.arguments),
            dim,
        ));
        lines.extend(result.lines().map(|l| Line::raw(format!("  {l}"))));
    } else if !result.is_empty() {
        let first = result.lines().next().unwrap_or("");
        let mut preview: String = first.chars().take(PREVIEW).collect();
        if first.chars().count() > PREVIEW || result.lines().count() > 1 {
            preview.push_str(" ...");
        }
        lines.push(Line::raw(format!("  {preview}")));
    }
    lines
}

/// Servers with their state, and their tools with on/off marks for this chat.
pub fn draw_mcp(frame: &mut Frame, app: &App, selected: usize, area: Rect) {
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .title(" MCP (Enter/Space switch a tool for this chat, Esc close) ");
    let tools = &app.tools;
    if !tools.configured {
        let text = "No MCP servers are configured. Add [[mcp]] entries to the config \
                    (see docs/MCP.md).";
        let paragraph = Paragraph::new(text).wrap(Wrap { trim: false }).block(block);
        frame.render_widget(paragraph, area);
        return;
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [servers_area, tools_area] =
        Layout::vertical([Constraint::Length(servers_height(app)), Constraint::Min(1)])
            .areas(inner);
    let servers: Vec<Line> = if tools.started {
        tools
            .servers
            .iter()
            .map(|server| {
                let (state, color) = match &server.status {
                    ServerStatus::Ready => {
                        (format!("ready, {} tools", server.tools.len()), Color::Green)
                    }
                    ServerStatus::Idle => ("starts when needed".to_owned(), Color::DarkGray),
                    ServerStatus::Starting => ("starting".to_owned(), Color::Yellow),
                    ServerStatus::Disabled => ("disabled in config".to_owned(), Color::DarkGray),
                    ServerStatus::Failed(why) => (format!("failed: {why}"), Color::Red),
                };
                let restarts = if server.restarts > 0 {
                    format!(" (restarted {}x)", server.restarts)
                } else {
                    String::new()
                };
                Line::from(vec![
                    Span::styled(
                        format!("{}: ", server.name),
                        Style::new().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("{state}{restarts}"), Style::new().fg(color)),
                ])
            })
            .collect()
    } else {
        vec![Line::raw("Starting MCP servers...")]
    };
    frame.render_widget(
        Paragraph::new(servers).wrap(Wrap { trim: false }),
        servers_area,
    );
    let items: Vec<ListItem> = tools
        .rows()
        .into_iter()
        .map(|(name, about)| {
            let mark = if tools.disabled.contains(&name) {
                "[ ]"
            } else {
                "[x]"
            };
            ListItem::new(format!("{mark} {name}  {about}"))
        })
        .collect();
    let list = List::new(items)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(list, tools_area, &mut state);
}

fn servers_height(app: &App) -> u16 {
    let rows = app.tools.servers.len().max(1) + 1;
    u16::try_from(rows).unwrap_or(u16::MAX)
}

/// "May this tool run?" with the full arguments.
pub fn draw_approval(frame: &mut Frame, prompt: &ApprovalPrompt, area: Rect) {
    let area = area.inner(Margin::new(4, 2));
    frame.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(Color::Yellow))
        .title(" Run this tool? y/Enter = once, a = always in this chat, n/Esc = deny ");
    let arguments = serde_json::from_str::<serde_json::Value>(&prompt.call.arguments)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_else(|_| prompt.call.arguments.clone());
    let mut lines = vec![
        Line::from(vec![
            Span::raw("Tool: "),
            Span::styled(
                prompt.call.name.clone(),
                Style::new().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::raw("Arguments:"),
    ];
    lines.extend(arguments.lines().map(|l| Line::raw(format!("  {l}"))));
    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(paragraph, area);
}

/// Resource or prompt picker (Ctrl-R / Ctrl-G), or the argument form of the chosen item.
pub fn draw_pick(frame: &mut Frame, pick: &AttachPicker, area: Rect) {
    let area = area.inner(Margin::new(2, 1));
    frame.render_widget(Clear, area);
    let what = match pick.kind {
        PickKind::Resources => "MCP resources",
        PickKind::Prompts => "MCP prompts",
    };
    if let Some((fields, field)) = &pick.form {
        let block = Block::new().borders(Borders::ALL).title(format!(
            " {what}: arguments (Up/Down field, Enter use, Esc back) "
        ));
        let mut lines: Vec<Line> = fields
            .iter()
            .enumerate()
            .map(|(i, (name, value))| {
                let line = Line::raw(format!(
                    "{name:>16}: {value}{}",
                    if i == *field { "_" } else { "" }
                ));
                if i == *field {
                    line.style(Style::new().add_modifier(Modifier::REVERSED))
                } else {
                    line
                }
            })
            .collect();
        if let Some(error) = &pick.error {
            lines.push(Line::default());
            lines.push(Line::raw(error.clone()));
        }
        frame.render_widget(Paragraph::new(lines).block(block), area);
        return;
    }
    let block = Block::new()
        .borders(Borders::ALL)
        .title(format!(" {what} (Enter use, Esc close) "));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if pick.items.is_empty() {
        let text = "Nothing here: no ready MCP server offers any (Ctrl-T shows the servers).";
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), inner);
        return;
    }
    let [rows, note] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
    let items: Vec<ListItem> = pick
        .items
        .iter()
        .map(|item| {
            ListItem::new(match item {
                PickItem::Resource {
                    server,
                    uri,
                    name,
                    size,
                } => {
                    let size = size.map_or_else(
                        || "size ?".to_owned(),
                        |s| format!("{} KiB", s.div_ceil(1024)),
                    );
                    format!("{server}: {name}  {uri}  ({size})")
                }
                PickItem::Template {
                    server,
                    template,
                    name,
                } => {
                    format!("{server}: {name}  {template}  (template)")
                }
                PickItem::Prompt {
                    server,
                    name,
                    description,
                    arguments,
                } => {
                    let args: Vec<&str> = arguments.iter().map(|(n, _)| n.as_str()).collect();
                    format!("{server}: {name}({})  {description}", args.join(", "))
                }
            })
        })
        .collect();
    let list = List::new(items)
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(pick.selected));
    frame.render_stateful_widget(list, rows, &mut state);
    if let Some(error) = &pick.error {
        frame.render_widget(Paragraph::new(error.as_str()), note);
    }
}

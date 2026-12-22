//! The help screen text (`?` or F1), built from the key table in `keys.rs`.

use crate::keys::{BINDINGS, Context};

/// Section titles for the help screen, in display order.
pub const SECTIONS: [(Context, &str); 11] = [
    (Context::Chat, "Chat"),
    (Context::Any, "Everywhere"),
    (Context::Models, "Model picker (Ctrl-O)"),
    (Context::Chats, "Saved chats (Ctrl-L)"),
    (Context::Presets, "System prompts (Ctrl-P)"),
    (Context::Mcp, "MCP servers and tools (Ctrl-T)"),
    (Context::Approval, "Tool call and sampling approval"),
    (
        Context::Attach,
        "MCP resources and prompts (Ctrl-R, Ctrl-G)",
    ),
    (Context::Form, "Editing a name or form"),
    (Context::Confirm, "Delete questions"),
    (Context::Help, "This help"),
];

/// The help text: one line per binding row with help, grouped by section.
pub fn help_lines() -> Vec<String> {
    let mut lines = Vec::new();
    for (context, title) in SECTIONS {
        lines.push(title.to_owned());
        for binding in BINDINGS.iter().filter(|b| b.context == context) {
            if !binding.help.is_empty() {
                lines.push(format!("  {:<28} {}", binding.keys, binding.help));
            }
        }
        lines.push(String::new());
    }
    lines
}

//! Every key binding of the TUI, in one table (task 5.7). Screens ask `command()` what a
//! key means; the help screen (`?` or F1) lists the same table, so the two never disagree.
//! Typing plain text into the input box and form fields is the only thing not listed.

use crossterm::event::KeyCode;

pub use crate::keys_help::help_lines;

/// Where a key is pressed. `Any` applies everywhere unless the screen has its own binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Any,
    Chat,
    Models,
    Chats,
    Presets,
    /// Text fields: the system prompt form and renaming a chat.
    Form,
    /// "Delete? y = yes".
    Confirm,
    Help,
    /// The MCP screen (Ctrl-T).
    Mcp,
    /// "May this tool run?"
    Approval,
    /// Resource and prompt pickers (Ctrl-R, Ctrl-G).
    Attach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    StopOrQuit,
    Send,
    PageUp,
    PageDown,
    CursorLeft,
    CursorRight,
    CursorHome,
    CursorEnd,
    DeleteBack,
    DeleteForward,
    SelectAll,
    ClearInput,
    DeleteWord,
    Cut,
    Paste,
    OpenModels,
    OpenChats,
    OpenPresets,
    Help,
    Up,
    Down,
    Choose,
    Close,
    Reload,
    New,
    Rename,
    Edit,
    Delete,
    Save,
    Yes,
    OpenMcp,
    ToggleToolBlocks,
    Toggle,
    ApproveOnce,
    ApproveAlways,
    Deny,
    OpenResources,
    OpenPrompts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Plain(KeyCode),
    Ctrl(char),
}

pub struct Binding {
    pub context: Context,
    pub key: Key,
    pub command: Command,
    /// Shown in the help screen; rows with an empty `help` are extra keys for the row above.
    pub keys: &'static str,
    pub help: &'static str,
}

const fn bind(
    context: Context,
    key: Key,
    command: Command,
    keys: &'static str,
    help: &'static str,
) -> Binding {
    Binding {
        context,
        key,
        command,
        keys,
        help,
    }
}

use Command as C;
use Context as X;
use Key::{Ctrl, Plain};
use KeyCode as K;

#[path = "keys_table.rs"]
mod table;
pub use table::BINDINGS;

/// What a key means in this context, if anything; `Any` bindings apply when the context
/// has none for the key.
pub fn command(context: Context, code: KeyCode, ctrl: bool) -> Option<Command> {
    let key = match code {
        KeyCode::Char(c) if ctrl => Key::Ctrl(c.to_ascii_lowercase()),
        _ if ctrl => return None,
        code => Key::Plain(code),
    };
    let find = |context| {
        BINDINGS
            .iter()
            .find(|b| b.context == context && b.key == key)
            .map(|b| b.command)
    };
    find(context).or_else(|| find(Context::Any))
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;

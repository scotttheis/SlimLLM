//! MCP settings (Phase 6): `[mcp_server]` for `slimllm mcp`, and `[[mcp]]` entries for the
//! MCP servers SlimLLM's chat clients use.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// `[mcp_server]`: which tools `slimllm mcp` offers to MCP hosts.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct McpServerConfig {
    /// Tool names to offer; unset means all of them. Unknown names are an error when
    /// `slimllm mcp` starts.
    pub enabled_tools: Option<Vec<String>>,
    /// Offer `start_engine`, `stop_engine`, `load_model` and `unload_model`. Off by default:
    /// an MCP host should not stop the engine other programs use unless the user wants it.
    pub allow_engine_control: bool,
    /// Tools granted to each named remote API key. Missing names, unnamed keys and empty
    /// lists receive no remote tools. Values may also name configured outbound tools such
    /// as `files__read_file` for the OpenAI-compatible game chat route.
    pub grants: BTreeMap<String, Vec<String>>,
    /// Maximum duration for one OpenAI-compatible chat request (default 300 seconds).
    pub request_secs: u64,
    /// Maximum simultaneous game tool chats. The design caps this at two; excess requests
    /// receive a busy response instead of waiting in a queue.
    pub max_chats: usize,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            enabled_tools: None,
            allow_engine_control: false,
            grants: BTreeMap::new(),
            request_secs: 300,
            max_chats: 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum McpTransport {
    #[default]
    Stdio,
    Http,
}

/// Which MCP revision to use with a server.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum McpProtocol {
    /// `server/discover` first, the `initialize` handshake for old servers.
    #[default]
    Auto,
    /// The `initialize` handshake only (2025-11-25).
    Legacy,
    /// `server/discover` only (2026-07-28).
    Modern,
}

/// One `[[mcp]]` entry: an MCP server the chat clients start (stdio) or connect to (http).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct McpServerEntry {
    /// Short name; tools reach the model as `<name>__<tool>`.
    pub name: String,
    #[serde(default)]
    pub transport: McpTransport,
    /// stdio: the program to start, its arguments, extra environment and working folder.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// Values may be `${ENV_VAR}` references, so secrets stay out of the file.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// http: the server's Streamable HTTP address and extra headers (`${ENV_VAR}` allowed).
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// Only these tools (default: all); `tools_deny` removes tools after that.
    #[serde(default)]
    pub tools_allow: Option<Vec<String>>,
    #[serde(default)]
    pub tools_deny: Vec<String>,
    /// Tools that run without asking the user first (default: none).
    #[serde(default)]
    pub auto_approve: Vec<String>,
    /// Limit for starting the server and for each tool call.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Let the server ask the local model for completions (each request is shown to the
    /// user first). Off by default.
    #[serde(default)]
    pub sampling: bool,
    /// Let the server ask the user for input through a form (default on; declined
    /// automatically where nobody can answer, such as `slimllm chat`).
    #[serde(default = "enabled_by_default")]
    pub elicitation: bool,
    /// Folders the server may know about (MCP roots), sent when it asks. Default: none.
    #[serde(default)]
    pub roots: Vec<PathBuf>,
    /// `logging/setLevel` sent after start: debug, info, notice, warning, error,
    /// critical, alert or emergency.
    #[serde(default)]
    pub log_level: Option<String>,
    /// `auto` (default), `legacy` or `modern`, for a server that misbehaves on the probe.
    #[serde(default)]
    pub protocol: McpProtocol,
}

/// MCP logging levels, lowest first.
pub const LOG_LEVELS: [&str; 8] = [
    "debug",
    "info",
    "notice",
    "warning",
    "error",
    "critical",
    "alert",
    "emergency",
];

fn enabled_by_default() -> bool {
    true
}

fn default_timeout_secs() -> u64 {
    60
}

impl McpServerEntry {
    /// Whether the allow and deny lists let this tool through.
    #[must_use]
    pub fn tool_enabled(&self, tool: &str) -> bool {
        self.tools_allow
            .as_ref()
            .is_none_or(|allow| allow.iter().any(|t| t == tool))
            && !self.tools_deny.iter().any(|t| t == tool)
    }

    #[must_use]
    pub fn auto_approved(&self, tool: &str) -> bool {
        self.auto_approve.iter().any(|t| t == tool)
    }

    fn validate(&self) -> Result<()> {
        let bad = |why: &str| Err(Error::Message(format!("[[mcp]] '{}': {why}", self.name)));
        let name_ok = !self.name.is_empty()
            && self.name.len() <= 32
            && !self.name.contains("__")
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !name_ok {
            return bad("name must be 1-32 letters, digits, '-' or '_' (no '__')");
        }
        if self.timeout_secs == 0 {
            return bad("timeout_secs must be at least 1");
        }
        if let Some(level) = &self.log_level
            && !LOG_LEVELS.contains(&level.as_str())
        {
            return bad(
                "log_level must be one of debug, info, notice, warning, error, critical, alert, emergency",
            );
        }
        match self.transport {
            McpTransport::Stdio if self.command.as_deref().is_none_or(str::is_empty) => {
                bad("transport \"stdio\" needs `command`")
            }
            McpTransport::Http => match self.url.as_deref() {
                None | Some("") => bad("transport \"http\" needs `url`"),
                Some(url) if url.starts_with("https://") => bad(
                    "https is not supported (SlimLLM is built without TLS); use http:// on a \
                     trusted network or a VPN",
                ),
                Some(url) if !url.starts_with("http://") => bad("`url` must start with http://"),
                Some(_) => Ok(()),
            },
            McpTransport::Stdio => Ok(()),
        }
    }
}

/// Checks every entry and that names are unique.
pub fn validate_entries(entries: &[McpServerEntry]) -> Result<()> {
    let mut seen = HashSet::new();
    for entry in entries {
        entry.validate()?;
        if !seen.insert(entry.name.as_str()) {
            return Err(Error::Message(format!(
                "[[mcp]] name '{}' is used twice",
                entry.name
            )));
        }
    }
    Ok(())
}

/// Checks the per-key remote MCP grants in `[mcp_server]`.
pub fn validate_grants(grants: &BTreeMap<String, Vec<String>>) -> Result<()> {
    for (key_name, tools) in grants {
        crate::keys::validate_name(key_name).map_err(|error| {
            Error::Message(format!("[mcp_server.grants] invalid key name: {error}"))
        })?;
        let mut seen = HashSet::new();
        for tool in tools {
            if tool.is_empty() || tool.len() > 256 || tool.chars().any(char::is_control) {
                return Err(Error::Message(format!(
                    "[mcp_server.grants].{key_name}: tool names must be 1 to 256 characters without control characters"
                )));
            }
            if !seen.insert(tool) {
                return Err(Error::Message(format!(
                    "[mcp_server.grants].{key_name}: tool '{tool}' is listed more than once"
                )));
            }
        }
    }
    Ok(())
}

/// Validates the resource limits for the OpenAI-compatible game chat endpoint.
pub fn validate_game_chat_limits(config: &McpServerConfig) -> Result<()> {
    if !(1..=300).contains(&config.request_secs) {
        return Err(Error::Message(
            "[mcp_server] request_secs must be between 1 and 300".into(),
        ));
    }
    if !(1..=2).contains(&config.max_chats) {
        return Err(Error::Message(
            "[mcp_server] max_chats must be 1 or 2".into(),
        ));
    }
    Ok(())
}

/// Replaces every `${NAME}` with that environment variable; a missing one is an error, so
/// a server never starts with an empty secret.
pub fn expand_env(value: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            return Err(Error::Message(format!("unclosed `${{` in '{value}'")));
        };
        let name = &after[..end];
        let found = std::env::var(name)
            .map_err(|_| Error::Message(format!("environment variable {name} is not set")))?;
        out.push_str(&found);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
#[path = "mcp_config_tests.rs"]
mod tests;

//! SlimLLM as an MCP client: the manager for `[[mcp]]` servers (task 6.6) and the requests
//! servers may send back (task 6.10).

mod handler;
mod manager;
pub mod requests;
mod sampling;
mod transport;

pub use handler::McpEvent;
pub use manager::{CallError, McpManager, NAME_SEPARATOR, ServerStatus, ServerView};
pub use requests::{ClientHooks, ServerRequest};

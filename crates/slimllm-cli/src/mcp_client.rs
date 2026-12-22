//! MCP client features of the plain CLI (task 6.11): `slimllm mcp list`, `slimllm mcp call`,
//! and the tool loop behind `slimllm chat --tools`.

use anyhow::{Context as _, bail};
use serde_json::{Value, json};
use slimllm_core::chat::{ChatClient, ChatRequest};
use slimllm_mcp::client::{ClientHooks, McpManager, ServerStatus, ServerView};
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, DEFAULT_MAX_TOOL_ROUNDS, LoopEvent, LoopOutcome,
    PendingCall, ToolLoop, result_text,
};

use crate::Ctx;

#[derive(Debug, clap::Subcommand)]
pub enum McpCommand {
    /// Start the [[mcp]] servers and show their state, tools, resources and prompts.
    List {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Call one tool of one [[mcp]] server directly and print the result.
    Call {
        server: String,
        tool: String,
        /// Arguments as a JSON object, e.g. '{"a": 2}' (default {}).
        arguments: Option<String>,
    },
}

/// Runs `work` until it ends or the user presses Ctrl-C (then `None`). Callers shut the
/// MCP servers down either way: a hidden stdio child gets no Ctrl-C of its own, and one busy
/// in a long tool call would otherwise keep running after SlimLLM exits.
async fn until_ctrl_c<T>(work: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        out = work => Some(out),
        _ = tokio::signal::ctrl_c() => None,
    }
}

/// Starts the configured servers (or just `only`). No front end: sampling is refused and
/// elicitation declined.
async fn start(ctx: &Ctx, only: Option<&str>) -> anyhow::Result<McpManager> {
    let entries: Vec<_> = ctx
        .config
        .mcp
        .iter()
        .filter(|e| only.is_none_or(|name| e.name == name))
        .cloned()
        .collect();
    if entries.is_empty() {
        match only {
            Some(name) => bail!("no [[mcp]] server named '{name}' in the config"),
            None => bail!("no [[mcp]] servers are configured (see docs/MCP.md)"),
        }
    }
    let (manager, _events) =
        McpManager::start(&entries, ctx.paths.logs_dir(), ClientHooks::default()).await;
    Ok(manager)
}

pub async fn run(ctx: &Ctx, command: McpCommand) -> anyhow::Result<()> {
    match command {
        McpCommand::List { json } => {
            let manager = start(ctx, None).await?;
            let servers = manager.servers().await;
            manager.shutdown().await;
            if json {
                let list: Vec<Value> = servers.iter().map(server_json).collect();
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                for server in &servers {
                    print_server(server);
                }
            }
            Ok(())
        }
        McpCommand::Call {
            server,
            tool,
            arguments,
        } => {
            let arguments = match arguments.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(text) => match serde_json::from_str::<Value>(text) {
                    Ok(Value::Object(object)) => Some(object),
                    Ok(_) => bail!("the arguments must be a JSON object, e.g. '{{\"a\": 2}}'"),
                    Err(error) => bail!("the arguments are not valid JSON: {error}"),
                },
            };
            let manager = start(ctx, Some(&server)).await?;
            if let Some(view) = manager.servers().await.first()
                && let ServerStatus::Failed(why) = &view.status
            {
                manager.shutdown().await;
                bail!("MCP server '{server}' failed: {why}");
            }
            let result =
                until_ctrl_c(manager.call_tool(&format!("{server}__{tool}"), arguments)).await;
            manager.shutdown().await;
            let Some(result) = result else {
                bail!("cancelled (Ctrl-C)");
            };
            let result = result.with_context(|| format!("calling {server}/{tool}"))?;
            println!("{}", result_text(&result));
            if result.is_error == Some(true) {
                bail!("the tool reported an error");
            }
            Ok(())
        }
    }
}

fn status_text(status: &ServerStatus) -> String {
    match status {
        ServerStatus::Ready => "ready".into(),
        ServerStatus::Starting => "starting".into(),
        ServerStatus::Idle => "starts when needed".into(),
        ServerStatus::Disabled => "disabled".into(),
        ServerStatus::Failed(why) => format!("failed: {why}"),
    }
}

fn server_json(server: &ServerView) -> Value {
    json!({
        "name": server.name,
        "status": status_text(&server.status),
        "revision": server.revision,
        "tools": server.tools.iter().map(|t| json!({"name": t.name, "description": t.description})).collect::<Vec<_>>(),
        "resources": server.resources.iter().map(|r| json!({"uri": r.uri, "name": r.name, "size": r.size})).collect::<Vec<_>>(),
        "resource_templates": server.templates.iter().map(|t| t.uri_template.clone()).collect::<Vec<_>>(),
        "prompts": server.prompts.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
    })
}

fn print_server(server: &ServerView) {
    let revision = server
        .revision
        .as_ref()
        .map(|r| format!(" (MCP {r})"))
        .unwrap_or_default();
    println!("{}: {}{revision}", server.name, status_text(&server.status));
    for tool in &server.tools {
        println!(
            "  tool     {}  {}",
            tool.name,
            tool.description.as_deref().unwrap_or("")
        );
    }
    for resource in &server.resources {
        println!("  resource {}  ({})", resource.uri, resource.name);
    }
    for template in &server.templates {
        println!("  template {}  ({})", template.uri_template, template.name);
    }
    for prompt in &server.prompts {
        println!(
            "  prompt   {}  {}",
            prompt.name,
            prompt.description.as_deref().unwrap_or("")
        );
    }
}

/// Non-interactive approval: tools not in `auto_approve` are denied unless `--yes`.
struct CliApprover {
    yes: bool,
}

impl Approver for CliApprover {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        if self.yes {
            Approval::Once
        } else {
            eprintln!(
                "[tool] {} denied (not in auto_approve; --yes allows it)",
                call.name
            );
            Approval::Deny
        }
    }
}

/// `slimllm chat --tools`: the tool loop with the answer on stdout and every call on stderr.
pub async fn chat_with_tools(
    ctx: &Ctx,
    client: &ChatClient,
    request: ChatRequest,
    yes: bool,
) -> anyhow::Result<LoopOutcome> {
    if yes {
        eprintln!("warning: --yes lets the model run every MCP tool without asking");
    }
    let manager = start(ctx, None).await?;
    for server in manager.servers().await {
        if let ServerStatus::Failed(why) = &server.status {
            eprintln!("warning: MCP server '{}' failed: {why}", server.name);
        }
    }
    let tool_loop = ToolLoop {
        window: None,
        client,
        manager: &manager,
        max_tool_rounds: ctx
            .config
            .client
            .max_tool_rounds
            .unwrap_or(DEFAULT_MAX_TOOL_ROUNDS),
        enabled: None,
        web: None,
        computer: None,
        picture: false,
        disabled: None,
    };
    let mut approver = CliApprover { yes };
    let mut events = |event| {
        use std::io::Write as _;
        match event {
            LoopEvent::Content(text) => {
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(text.as_bytes());
                let _ = out.flush();
            }
            LoopEvent::Tokens(_) => {}
            // This caller uses the ordinary tool loop; only the TUI accepts messages mid-reply.
            LoopEvent::Interjected { .. } => {}
            LoopEvent::Notice(text) => eprintln!("[slimllm] {text}"),
            LoopEvent::CallStarted(call) => eprintln!("[tool] {} {}", call.name, call.arguments),
            LoopEvent::CallFinished {
                call,
                text,
                elapsed,
                ..
            } => {
                let first = text.lines().next().unwrap_or("");
                eprintln!(
                    "[tool] {} -> {first} ({:.1} s)",
                    call.name,
                    elapsed.as_secs_f64()
                );
            }
        }
    };
    let result = until_ctrl_c(tool_loop.run(
        request,
        &mut ChatApprovals::default(),
        &mut approver,
        &mut events,
    ))
    .await;
    manager.shutdown().await;
    match result {
        Some(result) => Ok(result?),
        None => bail!("cancelled (Ctrl-C)"),
    }
}

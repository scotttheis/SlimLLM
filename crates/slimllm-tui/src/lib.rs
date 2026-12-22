//! Terminal chat client for SlimLLM (`slimllm tui`). It is a plain API client of
//! llama-server (the project plan 1.3.3).

mod app;
mod attach;
mod chatlist;
mod context;
mod full_access;
mod input;
mod keys;
mod keys_help;
mod mcp_tasks;
mod overlay;
mod picker;
mod presetscreen;
mod replies;
mod server_requests;
mod slash;
mod tool_views;
mod tools_ui;
mod ui;

use std::io::IsTerminal as _;
use std::path::Path;
use std::sync::Arc;

use crossterm::event::{DisableMouseCapture, EnableMouseCapture, Event, EventStream};
use crossterm::execute;
use futures_util::StreamExt as _;
use ratatui::DefaultTerminal;
use slimllm_core::chat::{ChatClient, auto_model};
use slimllm_core::chats::{ChatStore, JsonChatStore};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_core::paths::AppPaths;
use slimllm_core::presets::PresetFile;
use slimllm_core::{Error, Result};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::app::{Action, App, ChatsAction, Outgoing, Reply, Role};

pub use crate::full_access::{FullAccess, Instructions};
pub use crate::mcp_tasks::McpOptions;
use crate::mcp_tasks::ReplySender;

mod actions;
use actions::{
    Clipboard, answer, change_dir, chats_action, fetch_models, quit, save, save_presets,
};

const STATUS_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// Runs the TUI until the user quits. The terminal is restored on every exit path; on a
/// panic, ratatui's panic hook (installed by `try_init`) restores it before the message.
/// Chats are saved as JSON files in the chats dir after every answer; system prompts
/// come from `chat_presets.json` in the data dir.
/// `[[mcp]]` servers in `mcp` start in the background; their tools are offered to the model.
pub async fn run(settings: ClientSettings, paths: &AppPaths, mcp: McpOptions) -> Result<()> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(Error::Message(
            "slimllm tui needs an interactive terminal; use `slimllm chat` for scripts".into(),
        ));
    }
    let client = Arc::new(ChatClient::new(&settings)?);
    let router = Arc::new(RouterClient::new(
        settings.base_url.clone(),
        settings.api_key.clone(),
    )?);
    let store = JsonChatStore::new(paths.chats_dir());
    let presets_path = paths.chat_presets_file();
    let mut app = App::new(settings);
    app.tools.configured = !mcp.entries.is_empty();
    app.max_resource_kib = mcp.max_resource_kib;
    if let Some(full) = &mcp.full_access {
        app.push(Role::Info, full.notice.clone());
    }
    match PresetFile::load(&presets_path) {
        Ok(presets) => app.presets = presets,
        Err(error) => app.push(
            Role::Info,
            format!("{error}; using the built-in system prompts."),
        ),
    }
    let mut terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
    // Mouse capture: drag to select, wheel to scroll, right click to paste.
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    // Also undone on a panic, so the console is left usable.
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        restore(panic);
    }));
    let result = event_loop(
        &mut terminal,
        app,
        client,
        router,
        &store,
        &presets_path,
        &mcp,
    )
    .await;
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::try_restore()?;
    result
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    mut app: App,
    client: Arc<ChatClient>,
    router: Arc<RouterClient>,
    store: &dyn ChatStore,
    presets_path: &Path,
    mcp: &McpOptions,
) -> Result<()> {
    let mut events = EventStream::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut mcp_ready = mcp_tasks::start(mcp, app.settings.clone(), tx.clone());
    let mut manager: Option<slimllm_mcp::client::McpManager> = None;
    // `/cd` replaces it.
    let mut full_access = mcp.full_access.clone();
    if let Some(full) = &full_access {
        // The built-in tools need no MCP server: be ready for the first message.
        let hooks = slimllm_mcp::client::ClientHooks::default();
        let (none, _) =
            slimllm_mcp::client::McpManager::start(&[], mcp.logs_dir.clone(), hooks).await;
        manager = Some(none);
        full_access::warm_up(
            client.clone(),
            app.settings.clone(),
            full.clone(),
            mcp.entries
                .iter()
                .filter(|e| e.enabled)
                .map(|e| e.name.clone())
                .collect(),
            tx.clone(),
        );
    }
    let mut task: Option<JoinHandle<()>> = None;
    let mut interjection_tx: Option<mpsc::UnboundedSender<String>> = None;
    let mut measured = None;
    let mut models_task: Option<JoinHandle<()>> = None;
    // While a model loads, the status bar follows the router (`GET /models`) once a second.
    let mut tick = tokio::time::interval(STATUS_POLL);
    // Kept for the whole run: some systems drop copied text with its owner.
    let mut clipboard = Clipboard::default();
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        app.tool_loop = manager.is_some();
        terminal.draw(|frame| ui::draw(frame, &app))?;
        let mut next = Action::None;
        tokio::select! {
            event = events.next() => {
                let Some(event) = event else { break };
                next = match event? {
                    Event::Key(key) => app.handle_key(key),
                    Event::Mouse(mouse) => app.handle_mouse(mouse),
                    Event::Resize(..) => Action::None,
                    _ => continue,
                };
            }
            _ = tick.tick() => {
                if app.wants_model_status() {
                    fetch_models(&router, &tx, &mut models_task);
                }
            }
            Some((id, reply)) = rx.recv() => {
                app.on_reply(id, reply);
                if app.streaming.is_none() {
                    interjection_tx = None;
                }
            },
            Some(ready) = mcp_ready.recv() => manager = Some(ready),
        }
        if matches!(next, Action::None) {
            next = app.follow_up();
        }
        match next {
            Action::Quit => break,
            Action::Copy(text) => clipboard.copy(&mut app, text),
            Action::Paste => clipboard.paste(&mut app),
            Action::Cancel => {
                // Aborting drops the HTTP response, which closes the connection;
                // llama-server then stops generating.
                interjection_tx = None;
                if let Some(task) = task.take() {
                    task.abort();
                }
                app.cancel();
            }
            Action::Interject(text) => {
                let accepted = interjection_tx
                    .as_ref()
                    .is_some_and(|sender| sender.send(text.clone()).is_ok());
                if accepted {
                    app.interjection_queued(text);
                } else {
                    app.defer_interjection(text);
                }
            }
            Action::Send(outgoing) => {
                let settings = app.settings.clone();
                let (sender, receiver) = mpsc::unbounded_channel();
                interjection_tx = Some(sender);
                task = Some(match &manager {
                    Some(manager) => tokio::spawn(mcp_tasks::answer_with_tools(
                        (client.clone(), router.clone()),
                        manager.clone(),
                        settings,
                        outgoing,
                        tx.clone(),
                        mcp.max_tool_rounds,
                        full_access.clone(),
                        receiver,
                    )),
                    None => tokio::spawn(answer(
                        client.clone(),
                        settings,
                        outgoing,
                        tx.clone(),
                        receiver,
                    )),
                });
            }
            Action::FetchMcp => {
                if let Some(manager) = &manager {
                    mcp_tasks::fetch_servers(manager, &tx);
                }
            }
            Action::ReadResource { server, uri } => match &manager {
                Some(manager) => mcp_tasks::read_resource(manager, server, uri, &tx),
                None => app.push(Role::Info, "MCP servers are not ready yet."),
            },
            Action::GetPrompt {
                server,
                name,
                arguments,
            } => match &manager {
                Some(manager) => mcp_tasks::get_prompt(manager, server, name, arguments, &tx),
                None => app.push(Role::Info, "MCP servers are not ready yet."),
            },
            Action::FetchModels => fetch_models(&router, &tx, &mut models_task),
            Action::Chats(action) => chats_action(&mut app, store, action),
            Action::SavePresets => save_presets(&mut app, presets_path),
            Action::ShowContext => context::measure(
                router.clone(),
                app.settings.clone(),
                full_access.as_ref(),
                app.history(),
                true,
                tx.clone(),
            ),
            Action::Compact { id, request } => {
                interjection_tx = None;
                task = Some(tokio::spawn(context::summarize(
                    client.clone(),
                    app.settings.clone(),
                    id,
                    request,
                    tx.clone(),
                )));
            }
            Action::ChangeDir(folder) => change_dir(&mut app, &mut full_access, &folder),
            Action::None => {}
        }
        save(&mut app, store);
        // Refresh the status bar's context figure when the conversation changed.
        let stamp = (
            app.context_stamp(),
            full_access.as_ref().map(|f| f.dir().to_path_buf()),
        );
        if measured.as_ref() != Some(&stamp) {
            measured = Some(stamp);
            context::measure(
                router.clone(),
                app.settings.clone(),
                full_access.as_ref(),
                app.history(),
                false,
                tx.clone(),
            );
        }
    }
    quit(&mut app, store);
    drop(interjection_tx);
    for task in [task, models_task].into_iter().flatten() {
        task.abort();
    }
    if let Some(manager) = manager {
        manager.shutdown().await;
    }
    Ok(())
}

#[cfg(test)]
#[path = "chatlist_tests.rs"]
mod chatlist_tests;

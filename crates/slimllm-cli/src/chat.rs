//! `slimllm chat "prompt"`: one question, the answer streamed to stdout (task 5.8).
//! Status and errors go to stderr, so the answer can be piped.

use std::io::{Read as _, Write as _};

use anyhow::{Context as _, bail};
use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, WireMessage, auto_model};
use slimllm_core::client::{ClientOverrides, resolve_client};
use slimllm_core::presets::PresetFile;

use crate::Ctx;

/// Server connection options shared by `tui` and `chat`.
#[derive(Debug, clap::Args)]
pub struct ClientArgs {
    /// Server address, e.g. http://192.168.0.10:8080 (default: SLIMLLM_URL, then
    /// [client] url, then this computer's engine).
    #[arg(long)]
    pub url: Option<String>,
    /// API key (default: SLIMLLM_KEY, then [client] key). Other users of this computer
    /// can see command-line arguments, so prefer SLIMLLM_KEY.
    #[arg(long)]
    pub key: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct ChatArgs {
    /// The question. Leave it out or use "-" to read it from standard input.
    pub prompt: Option<String>,
    /// Model id (default: [client] model, then the loaded model, then the first listed).
    #[arg(long)]
    pub model: Option<String>,
    /// Sampler preset name from chat_presets.json (see the TUI's Ctrl-P screen).
    #[arg(long)]
    pub preset: Option<String>,
    /// System prompt name from chat_presets.json.
    #[arg(long)]
    pub system: Option<String>,
    /// Let the model use tools from the [[mcp]] servers. Only tools listed in
    /// `auto_approve` run; others are refused unless --yes. Calls are shown on stderr.
    #[arg(long)]
    pub tools: bool,
    /// With --tools: run every tool the model calls without asking (prints a warning).
    #[arg(long, requires = "tools")]
    pub yes: bool,
    #[command(flatten)]
    pub client: ClientArgs,
}

pub async fn chat(ctx: &Ctx, args: ChatArgs) -> anyhow::Result<()> {
    let prompt = match args.prompt.as_deref() {
        None | Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .context("cannot read the question from standard input")?;
            text
        }
        Some(text) => text.to_owned(),
    };
    if prompt.trim().is_empty() {
        bail!("the question is empty; usage: slimllm chat \"your question\"");
    }

    let presets = PresetFile::load(&ctx.paths.chat_presets_file())?;
    let mut messages = Vec::new();
    if let Some(name) = &args.system {
        let system = presets.system_prompt(name).with_context(|| {
            format!(
                "no system prompt named '{name}'; known: {}",
                names(presets.system_prompts.iter().map(|p| &p.name))
            )
        })?;
        messages.push(WireMessage::new("system", &system.prompt));
    }
    messages.push(WireMessage::new("user", prompt.trim_end()));
    let params = match &args.preset {
        None => serde_json::Map::new(),
        Some(name) => presets
            .preset(name)
            .with_context(|| {
                format!(
                    "no preset named '{name}'; known: {}",
                    names(presets.presets.iter().map(|p| &p.name))
                )
            })?
            .params(),
    };

    let overrides = ClientOverrides::from_env(args.client.url, args.client.key);
    let settings = resolve_client(&ctx.config, &ctx.paths, overrides)?;
    let model = match args.model.or_else(|| settings.model.clone()) {
        Some(model) => model,
        None => auto_model(&settings).await?,
    };
    let client = ChatClient::new(&settings)?;
    let request = ChatRequest {
        model: Some(model),
        messages,
        params,
    };
    if args.tools {
        let outcome = crate::mcp_client::chat_with_tools(ctx, &client, request, args.yes).await?;
        println!();
        if let Some(why) = outcome.stopped {
            eprintln!("note: tool loop {why}");
        }
        if outcome.finish.finish_reason.as_deref() == Some("length") {
            eprintln!("note: the answer was cut off (token or context limit reached)");
        }
        return Ok(());
    }
    let mut stream = client.stream(&request).await?;
    let mut stdout = std::io::stdout().lock();
    while let Some(event) = stream.next().await {
        match event? {
            StreamEvent::Content(text) => {
                stdout.write_all(text.as_bytes())?;
                stdout.flush()?;
            }
            // No `tools` are sent without --tools (task 6.11), so none are called.
            StreamEvent::ToolCallDelta { .. } | StreamEvent::Tokens(_) => {}
            StreamEvent::Done(finish) => {
                writeln!(stdout)?;
                if finish.finish_reason.as_deref() == Some("length") {
                    eprintln!("note: the answer was cut off (token or context limit reached)");
                }
                return Ok(());
            }
        }
    }
    writeln!(stdout)?;
    Ok(())
}

fn names<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let list: Vec<&str> = names.map(String::as_str).collect();
    if list.is_empty() {
        "none".to_owned()
    } else {
        list.join(", ")
    }
}

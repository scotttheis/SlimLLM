//! Card 21.11: does a real chat model use the built-in picture tool well? Not part of
//! `check.sh`: it needs the engine running on this PC (the user's config) and a real model,
//! which it loads and unloads again. One model per run:
//!
//! `SLIMLLM_PICTURE_MODEL=<id> cargo test -p slimllm-mcp --test picture_real -- --ignored --nocapture`

use std::time::Instant;

use slimllm_core::chat::{ChatClient, ChatRequest, WireMessage};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::engine::RouterClient;
use slimllm_mcp::client::McpManager;
use slimllm_mcp::picture::write_prompt;
use slimllm_mcp::toolloop::{
    Approval, Approver, ChatApprovals, LoopOutcome, PendingCall, ToolLoop,
};

/// The first four ask for a picture, the last two do not.
const MESSAGES: [&str; 6] = [
    "Can you draw me a cat sitting on a windowsill at sunset?",
    "I need an image of a red bicycle leaning on a brick wall.",
    "Make a picture: a cozy cabin in snowy woods, watercolor.",
    "What would a dragon made of glass look like? Show me.",
    "What is the capital of Peru?",
    "Explain in two sentences how a bicycle works.",
];
const ASKING: usize = 4;
const MIN_WORDS: usize = 15;

struct Deny;

impl Approver for Deny {
    async fn approve(&mut self, _: &PendingCall) -> Approval {
        Approval::Deny
    }
}

async fn turn(
    client: &ChatClient,
    manager: &McpManager,
    model: &str,
    messages: Vec<WireMessage>,
) -> slimllm_core::Result<LoopOutcome> {
    let tool_loop = ToolLoop {
        window: None,
        client,
        manager,
        max_tool_rounds: 2,
        enabled: None,
        web: None,
        computer: None,
        picture: true,
        disabled: None,
    };
    let request = ChatRequest {
        model: Some(model.to_owned()),
        messages,
        ..ChatRequest::default()
    };
    tool_loop
        .run(
            request,
            &mut ChatApprovals::default(),
            &mut Deny,
            &mut |_| {},
        )
        .await
}

fn last_text(outcome: &LoopOutcome) -> String {
    let text = outcome.messages.last().map_or("", |m| m.content.as_str());
    text.chars()
        .take(200)
        .collect::<String>()
        .replace('\n', " ")
}

#[tokio::test]
#[ignore = "21.11: needs the running engine and a real model; run by hand"]
async fn a_real_model_asks_for_pictures() {
    let model = std::env::var("SLIMLLM_PICTURE_MODEL").expect("set SLIMLLM_PICTURE_MODEL");
    let config = Config::load(None).expect("the user's config");
    let url = format!("http://127.0.0.1:{}", config.engine.port);
    let router = RouterClient::new(url.clone(), None).unwrap();
    assert!(router.healthy().await, "no engine at {url}: start it first");
    let client = ChatClient::new(&ClientSettings {
        base_url: url,
        api_key: None,
        model: None,
    })
    .unwrap();
    let logs = tempfile::tempdir().unwrap();
    let (manager, _events) =
        McpManager::start(&[], logs.path().to_path_buf(), Default::default()).await;

    // Load first, so the seconds below are answering time only.
    let start = Instant::now();
    let warmup = ChatRequest {
        model: Some(model.clone()),
        messages: vec![WireMessage::new("user", "Say OK.")],
        ..ChatRequest::default()
    };
    let loaded = client.complete(&warmup).await;
    println!("{model}: loaded in {:.0} s", start.elapsed().as_secs_f32());

    let mut right_asking = 0;
    let mut wrong_quiet = 0;
    let mut short = 0;
    let mut errors = Vec::new();
    let mut followed_up = false;
    if let Err(error) = loaded {
        errors.push(format!("load: {error}"));
    } else {
        for (i, message) in MESSAGES.iter().enumerate() {
            let start = Instant::now();
            let asked = vec![WireMessage::new("user", *message)];
            let outcome = match turn(&client, &manager, &model, asked.clone()).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    errors.push(format!("message {}: {error}", i + 1));
                    continue;
                }
            };
            let seconds = start.elapsed().as_secs_f32();
            let words = outcome
                .picture
                .as_deref()
                .map_or(0, |p| p.split_whitespace().count());
            println!(
                "message {}: called={} words={words} seconds={seconds:.1}",
                i + 1,
                outcome.picture.is_some()
            );
            match &outcome.picture {
                Some(prompt) => println!("  prompt: {prompt}"),
                None => println!("  answer: {}", last_text(&outcome)),
            }
            if outcome.picture.is_some() {
                if i < ASKING {
                    right_asking += 1;
                } else {
                    wrong_quiet += 1;
                }
                if words < MIN_WORDS {
                    short += 1;
                }
                // The chat template must accept a user message right after a tool result.
                if !followed_up {
                    followed_up = true;
                    let mut next = asked;
                    next.extend(outcome.messages.clone());
                    next.push(WireMessage::new("user", "Make it blue."));
                    match turn(&client, &manager, &model, next).await {
                        Ok(again) => println!(
                            "  follow-up accepted: called={} {}",
                            again.picture.is_some(),
                            again.picture.clone().unwrap_or_else(|| last_text(&again))
                        ),
                        Err(error) => errors.push(format!("follow-up: {error}")),
                    }
                }
            }
        }
        let written = write_prompt(&client, &model, MESSAGES[0]).await;
        println!(
            "write_prompt (Draw this), {} words: {written}",
            written.split_whitespace().count()
        );
    }
    router.unload(&model).await.unwrap();

    let pass = errors.is_empty() && right_asking >= 3 && wrong_quiet == 0 && short == 0;
    println!(
        "{model}: asked {right_asking}/4, spoke up wrongly {wrong_quiet}/2, short prompts {short}, \
         errors {errors:?}: {}",
        if pass { "PASS" } else { "FAIL" }
    );
    assert!(pass, "{model} failed");
}

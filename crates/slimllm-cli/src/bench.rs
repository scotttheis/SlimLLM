//! `slimllm bench` (task 7.2): sends N short requests one after another and prints latency,
//! time to the first token, and generation speed (llama-server's `timings`).

use std::time::{Duration, Instant};

use anyhow::bail;
use slimllm_core::chat::{ChatClient, ChatRequest, StreamEvent, WireMessage, auto_model};
use slimllm_core::client::{ClientOverrides, resolve_client};

use crate::Ctx;
use crate::chat::ClientArgs;

#[derive(Debug, clap::Args)]
pub struct BenchArgs {
    /// Number of requests.
    #[arg(short = 'n', long, default_value_t = 5)]
    pub count: usize,
    /// Model id (default: [client] model, then the loaded model, then the first listed).
    #[arg(long)]
    pub model: Option<String>,
    /// Longest answer per request, in tokens.
    #[arg(long, default_value_t = 64)]
    pub max_tokens: u32,
    /// The question sent each time.
    #[arg(long, default_value = "Write one sentence about the sea.")]
    pub prompt: String,
    #[command(flatten)]
    pub client: ClientArgs,
}

struct Run {
    total: Duration,
    first_token: Option<Duration>,
    tokens_per_sec: Option<f64>,
}

pub async fn bench(ctx: &Ctx, args: BenchArgs) -> anyhow::Result<()> {
    if args.count == 0 {
        bail!("--count must be at least 1");
    }
    let overrides = ClientOverrides::from_env(args.client.url, args.client.key);
    let settings = resolve_client(&ctx.config, &ctx.paths, overrides)?;
    let model = match args.model.or_else(|| settings.model.clone()) {
        Some(model) => model,
        None => auto_model(&settings).await?,
    };
    let client = ChatClient::new(&settings)?;
    println!(
        "Benchmark: {} request(s) to {} at {}, up to {} tokens each",
        args.count, model, settings.base_url, args.max_tokens
    );
    let mut runs = Vec::new();
    for i in 1..=args.count {
        let mut request = ChatRequest {
            model: Some(model.clone()),
            messages: vec![WireMessage::new("user", &args.prompt)],
            ..ChatRequest::default()
        };
        request
            .params
            .insert("max_tokens".into(), args.max_tokens.into());
        let run = one(&client, &request).await?;
        println!(
            "  #{i}: {:>7.2} s total, first token {}, {}",
            run.total.as_secs_f64(),
            run.first_token
                .map_or_else(|| "-".to_owned(), |t| format!("{:.2} s", t.as_secs_f64())),
            run.tokens_per_sec.map_or_else(
                || "speed not reported".to_owned(),
                |s| format!("{s:.1} tok/s")
            ),
        );
        runs.push(run);
    }
    summary(&runs);
    Ok(())
}

async fn one(client: &ChatClient, request: &ChatRequest) -> anyhow::Result<Run> {
    let started = Instant::now();
    let mut stream = client.stream(request).await?;
    let mut first_token = None;
    let mut tokens_per_sec = None;
    while let Some(event) = stream.next().await {
        match event? {
            StreamEvent::Content(_) => {
                first_token.get_or_insert_with(|| started.elapsed());
            }
            StreamEvent::Done(finish) => tokens_per_sec = finish.tokens_per_sec,
            StreamEvent::ToolCallDelta { .. } | StreamEvent::Tokens(_) => {}
        }
    }
    Ok(Run {
        total: started.elapsed(),
        first_token,
        tokens_per_sec,
    })
}

fn summary(runs: &[Run]) {
    let seconds: Vec<f64> = runs.iter().map(|r| r.total.as_secs_f64()).collect();
    let min = seconds.iter().copied().fold(f64::INFINITY, f64::min);
    let max = seconds.iter().copied().fold(0.0, f64::max);
    let average = seconds.iter().sum::<f64>() / seconds.len() as f64;
    println!("Latency: min {min:.2} s, average {average:.2} s, max {max:.2} s");
    let speeds: Vec<f64> = runs.iter().filter_map(|r| r.tokens_per_sec).collect();
    if !speeds.is_empty() {
        let speed = speeds.iter().sum::<f64>() / speeds.len() as f64;
        println!("Generation speed: average {speed:.1} tok/s");
    }
    if runs.len() > 1 {
        println!("(The first request also includes loading the model if it was not loaded.)");
    }
}

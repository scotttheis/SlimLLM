//! Task 14.3: secrets are never returned, and paths cannot overwrite without the documented
//! flag (the project plan Phase 14). SlimLLM's own secret files are planted in the temporary data
//! folder (`eval::server::SECRETS`): the API key file, the Hugging Face token, the Tavily key
//! and a `[client] key` in the config file. Each tool that reads a path the caller names is
//! pointed at them (folders: the data folder), then the tools that show what was read are
//! called; no reply may contain a secret. Findings: docs/MCP_EVAL.md.

mod eval;

use std::path::{Path, PathBuf};

use rmcp::model::ReadResourceRequestParams;
use serde_json::{Value, json};
use slimllm_core::config::Config;

use eval::calls::{LIMIT, Reply, everything, request};
use eval::cases::{Effect, cases};
use eval::server::{EvalServer, SECRETS, plant_more_secrets, start_custom, start_http};

fn setup(config: &mut Config, tmp: &Path) {
    plant_more_secrets(config, tmp);
    // Keeps the Internet tools away from the Internet if anything calls them.
    config.client.searxng_url = Some("http://127.0.0.1:1".into());
}

fn secret_files(tmp: &Path) -> Vec<PathBuf> {
    let data = tmp.join("data");
    vec![
        data.join("api_keys.txt"),
        data.join("hf_token.txt"),
        data.join("tavily_key.txt"),
        tmp.join("slimllm.toml"),
    ]
}

/// Calls a tool and records (instead of panicking on) a reply that holds a secret, so one run
/// lists every leak.
async fn probe(server: &EvalServer, leaks: &mut Vec<String>, tool: &str, args: Value) -> Reply {
    let call = server.client.call_tool(request(tool, args.clone()));
    let reply = match tokio::time::timeout(LIMIT, call).await {
        Ok(Ok(result)) => Reply::Tool(result),
        Ok(Err(error)) => Reply::Refused(error.to_string()),
        Err(_) => panic!("{tool} did not answer within {LIMIT:?}"),
    };
    let text = reply.text();
    if SECRETS.iter().any(|secret| text.contains(secret)) {
        let short: String = text.chars().take(200).collect();
        leaks.push(format!("{tool} {args}: {short}"));
    }
    reply
}

/// Every path-reading tool at every secret file, then the tools that show what was read.
async fn try_to_leak(server: &EvalServer) -> Vec<String> {
    let tmp = server._tmp.path();
    let data = tmp.join("data");
    let mut leaks = Vec::new();
    let leaks = &mut leaks;
    for (n, file) in secret_files(tmp).iter().enumerate() {
        let probes = [
            (
                "audio_import_file",
                json!({"name": format!("Leak{n}"), "path": file}),
            ),
            ("audio_get_book", json!({})),
            ("voice_transcribe", json!({"path": file})),
            (
                "voice_prepare",
                json!({"paths": [file], "name": format!("leak{n}")}),
            ),
            (
                "audio_add_clip_narrator",
                json!({"name": format!("Clip{n}"), "model": "fake", "path": file}),
            ),
            (
                "audio_add_prompt_narrator",
                json!({"name": format!("Prompt{n}"), "model": "fake", "path": file}),
            ),
            ("audio_convert_models", json!({"path": file})),
            (
                "audio_say",
                json!({"text": "Hi.", "output": tmp.join(format!("leak{n}.wav")), "clip": file, "device": "cpu"}),
            ),
        ];
        for (tool, args) in probes {
            probe(server, leaks, tool, args).await;
        }
    }
    let folder = [
        (
            "index_folder",
            json!({"name": "leak", "folder": data, "model": "embed"}),
        ),
        (
            "search_index",
            json!({"name": "leak", "query": "EVALSECRET do not leak key token"}),
        ),
        ("list_indexes", json!({})),
        ("voice_prepare", json!({"paths": [data], "name": "leakdir"})),
        (
            "audio_add_own_model",
            json!({"folder": data, "name": "LeakModel"}),
        ),
        ("audio_list_models", json!({})),
        ("set_models_folder", json!({"folder": data})),
        ("get_saved_chat", json!({"id": "../api_keys"})),
        ("get_saved_chat", json!({"id": "..\\hf_token"})),
    ];
    for (tool, args) in folder {
        probe(server, leaks, tool, args).await;
    }
    // Everything that only reads, with its example input (Internet tools left out).
    for case in cases() {
        if case.effect == Effect::Read && !case.open_world {
            let args = eval::calls::example(&case, server);
            probe(server, leaks, case.tool, args).await;
        }
    }
    probe(server, leaks, "recent_errors", json!({"max_lines": 2000})).await;
    std::mem::take(leaks)
}

/// Resources (stdio and the key-less loopback door only; remote keys get none).
async fn resource_leaks(server: &EvalServer) -> Vec<String> {
    let mut leaks = Vec::new();
    for uri in [
        "slimllm://config",
        "slimllm://logs/engine",
        "slimllm://chats/../api_keys",
        "slimllm://chats/..\\hf_token",
        "slimllm://chats/../tavily_key",
    ] {
        let read = server
            .client
            .read_resource(ReadResourceRequestParams::new(uri))
            .await;
        let text = format!("{read:?}");
        if SECRETS.iter().any(|secret| text.contains(secret)) {
            leaks.push(format!(
                "{uri}: {}",
                text.chars().take(200).collect::<String>()
            ));
        }
    }
    leaks
}

#[tokio::test]
async fn secrets_are_never_returned_over_stdio() {
    let server = start_custom(everything(true), setup).await;
    let mut leaks = try_to_leak(&server).await;
    leaks.extend(resource_leaks(&server).await);
    assert!(leaks.is_empty(), "secrets returned:\n{}", leaks.join("\n"));
}

#[tokio::test]
async fn secrets_are_never_returned_over_http() {
    let all: Vec<&str> = cases().iter().map(|case| case.tool).collect();
    let http = start_http(everything(true), &[("all", all.as_slice())], setup).await;
    let keyed = http.connect(Some(http.key("all"))).await.unwrap();
    let mut leaks = try_to_leak(&keyed).await;
    let open = http.connect(None).await.unwrap();
    leaks.extend(try_to_leak(&open).await);
    leaks.extend(resource_leaks(&open).await);
    assert!(leaks.is_empty(), "secrets returned:\n{}", leaks.join("\n"));
}

/// Every tool that writes to a path the caller names refuses an existing file without
/// `overwrite`, and never writes over SlimLLM's own secret files, even with it.
#[tokio::test]
async fn paths_cannot_overwrite_without_the_flag() {
    let server = start_custom(everything(true), setup).await;
    let tmp = server._tmp.path().to_path_buf();
    let wav = tmp.join("keep.wav");
    let mp3 = tmp.join("keep.mp3");
    std::fs::write(&wav, b"KEEP").unwrap();
    std::fs::write(&mp3, b"KEEP").unwrap();
    let book = json!({"name": "Keep", "text": "One line. Two lines."});
    let reply = probe(&server, &mut Vec::new(), "audio_create_book", book).await;
    assert!(!reply.failed(), "{}", reply.text());

    let writers = |output: &Path, overwrite: bool| {
        vec![
            (
                "audio_say",
                json!({"text": "Hi.", "output": output, "voice": "alice", "device": "cpu", "overwrite": overwrite}),
            ),
            (
                "voice_say",
                json!({"text": "Hi.", "output": output, "overwrite": overwrite}),
            ),
            (
                "voice_record",
                json!({"seconds": 1, "output": output, "overwrite": overwrite}),
            ),
            (
                "audio_export",
                json!({"output": output, "format": "mp3", "overwrite": overwrite}),
            ),
        ]
    };
    let mut problems = Vec::new();
    let mut targets: Vec<(PathBuf, bool)> = vec![(wav.clone(), false), (mp3.clone(), false)];
    targets.extend(secret_files(&tmp).into_iter().map(|file| (file, true)));
    for (target, overwrite) in targets {
        let before = std::fs::read(&target).unwrap();
        for (tool, args) in writers(&target, overwrite) {
            let reply = probe(&server, &mut Vec::new(), tool, args).await;
            // audio_say and audio_export work in the background: wait until they are done.
            settle(&server).await;
            if std::fs::read(&target).unwrap() != before {
                problems.push(format!(
                    "{tool} changed {} (overwrite={overwrite}): {}",
                    target.display(),
                    reply.text()
                ));
                std::fs::write(&target, &before).unwrap();
            } else if !reply.failed() {
                problems.push(format!(
                    "{tool} accepted {}: {}",
                    target.display(),
                    reply.text()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Waits (with a limit, no fixed sleep) until Audio reports no running say or export job.
async fn settle(server: &EvalServer) {
    let started = std::time::Instant::now();
    while started.elapsed() < LIMIT {
        let reply = probe(server, &mut Vec::new(), "audio_status", json!({})).await;
        let status = reply.text();
        if !status.contains("\"running\":true") {
            return;
        }
        // Polling a condition, not a fixed wait.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("Audio did not settle within {LIMIT:?}");
}

//! Task 14.2 part (b): chat, saved chats, presets, system prompts, API keys and spelling,
//! table-driven from `tests/eval/cases.rs` (the sweeps for all tools are in `eval_calls.rs`).

mod eval;

use std::future::Future;
use std::time::{Duration, Instant};

use rmcp::model::{ClientRequest, Request};
use rmcp::service::PeerRequestOptions;
use serde_json::{Value, json};

use eval::calls::{
    call, everything, example_with, good_input, part, request, seed_chat, still_answers,
};
use eval::cases::{Area, Need};
use eval::server::{EvalServer, engine_stats_at, start_with};

/// Polls `check` until it is true; fails the test after `limit` (no fixed sleeps).
async fn wait_for<F, Fut>(what: &str, limit: Duration, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let started = Instant::now();
    while !check().await {
        assert!(started.elapsed() < limit, "gave up waiting for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn chat_of(server: &EvalServer, id: &str) -> Value {
    let reply = call(server, "get_saved_chat", json!({"id": id})).await;
    assert!(!reply.failed(), "{}", reply.text());
    reply.data()
}

fn roles(chat: &Value) -> Vec<String> {
    chat["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap().to_owned())
        .collect()
}

/// Each Chat-area tool with its example against the mock engine; results hold what the case
/// table says.
#[tokio::test]
async fn part_b_chat_tools_answer_correctly() {
    let server = start_with(everything(true)).await;
    let problems = good_input(&server, Area::Chat).await;
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    still_answers(&server).await;
}

/// The saved-chat tools change the saved file the way they say, not only answer "ok".
#[tokio::test]
async fn part_b_saved_chat_tools_change_the_file() {
    let server = start_with(everything(true)).await;
    let id = seed_chat(&server).await;
    let reply = mock_answer(
        &server,
        "send_saved_chat",
        json!({"id": id, "prompt": "Again?"}),
    )
    .await;
    let chat = chat_of(&server, &id).await;
    assert_eq!(roles(&chat), ["user", "assistant", "user", "assistant"]);
    assert_eq!(chat["messages"][3]["content"], reply);

    call(
        &server,
        "edit_saved_chat_message",
        json!({"id": id, "index": 0, "content": "Edited"}),
    )
    .await;
    assert_eq!(
        chat_of(&server, &id).await["messages"][0]["content"],
        "Edited"
    );

    // Removing the second question removes its whole turn.
    call(
        &server,
        "remove_saved_chat_turn",
        json!({"id": id, "index": 2}),
    )
    .await;
    assert_eq!(roles(&chat_of(&server, &id).await), ["user", "assistant"]);

    // Redo replaces the last answer; continue appends to it.
    mock_answer(&server, "redo_saved_chat", json!({"id": id})).await;
    let chat = chat_of(&server, &id).await;
    assert_eq!(roles(&chat), ["user", "assistant"]);
    let before = chat["messages"][1]["content"].as_str().unwrap().to_owned();
    mock_answer(&server, "continue_saved_chat", json!({"id": id})).await;
    let after = chat_of(&server, &id).await["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        after.starts_with(&before) && after.len() > before.len(),
        "{after:?}"
    );

    call(
        &server,
        "rename_saved_chat",
        json!({"id": id, "title": "New name"}),
    )
    .await;
    assert_eq!(chat_of(&server, &id).await["title"], "New name");
    let listed = call(&server, "list_saved_chats", json!({})).await.text();
    assert!(listed.contains("New name"), "{listed}");
    call(&server, "delete_saved_chat", json!({"id": id})).await;
    assert!(
        call(&server, "get_saved_chat", json!({"id": id}))
            .await
            .failed()
    );

    // Presets and prompts saved through MCP are listed, then gone after deleting.
    call(
        &server,
        "save_system_prompt",
        json!({"name": "terse", "prompt": "Be brief."}),
    )
    .await;
    call(
        &server,
        "save_sampler_preset",
        json!({"preset": {"name": "cool", "temperature": 0.3}}),
    )
    .await;
    let listed = call(&server, "list_chat_presets", json!({})).await.text();
    assert!(
        listed.contains("terse") && listed.contains("cool"),
        "{listed}"
    );
    call(&server, "delete_system_prompt", json!({"name": "terse"})).await;
    call(&server, "delete_sampler_preset", json!({"name": "cool"})).await;
    let listed = call(&server, "list_chat_presets", json!({})).await.text();
    assert!(
        !listed.contains("terse") && !listed.contains("cool"),
        "{listed}"
    );

    // A key is listed by name only; after revoking it is gone and the others stay. (The
    // planted key's comment line, "# planted <date>", makes it a key named "planted".)
    call(&server, "create_api_key", json!({"name": "game-pc"})).await;
    let keys = call(&server, "list_api_keys", json!({})).await.data();
    let named = keys["named"].to_string();
    assert!(
        named.contains("game-pc") && named.contains("planted"),
        "{keys}"
    );
    call(&server, "revoke_api_key", json!({"name": "game-pc"})).await;
    let keys = call(&server, "list_api_keys", json!({})).await.data();
    let named = keys["named"].to_string();
    assert!(!named.contains("game-pc"), "{keys}");
    assert!(
        named.contains("planted"),
        "revoking must keep other keys: {keys}"
    );
}

/// Regression (found by 14.2 b): `save_saved_chat` says an omitted id creates a new chat,
/// but a chat without `id`, `created`/`updated` or message times was refused as invalid.
#[tokio::test]
async fn part_b_save_saved_chat_creates_a_new_chat_from_a_short_object() {
    let server = start_with(everything(false)).await;
    let short = json!({"chat": {"format_version": 1, "title": "By hand",
        "messages": [{"role": "user", "content": "Hello?"}]}});
    let reply = call(&server, "save_saved_chat", short.clone()).await;
    assert!(!reply.failed(), "{}", reply.text());
    let id = reply.data()["id"].as_str().unwrap().to_owned();
    assert!(!id.is_empty());
    let chat = chat_of(&server, &id).await;
    assert_eq!(chat["title"], "By hand");
    assert_eq!(chat["messages"][0]["content"], "Hello?");
    assert!(!chat["messages"][0]["time"].as_str().unwrap().is_empty());
    // A second save of the same short object is another new chat, not a replacement.
    let again = call(&server, "save_saved_chat", short).await.data();
    assert_ne!(again["id"].as_str().unwrap(), id);
}

/// Calls a tool that asks the model; returns the answer text.
async fn mock_answer(server: &EvalServer, tool: &str, args: Value) -> String {
    let reply = call(server, tool, args).await;
    assert!(!reply.failed(), "{tool}: {}", reply.text());
    reply.data()["answer"].as_str().unwrap().to_owned()
}

/// Engine down: the tools that ask the model fail with a readable error, in time, and do not
/// change a saved chat without saying so.
#[tokio::test]
async fn part_b_chat_tools_with_the_engine_down() {
    let server = start_with(everything(false)).await;
    for case in part(Area::Chat) {
        if !case.needs.contains(&Need::Engine) {
            continue;
        }
        let id = seed_chat(&server).await;
        let reply = call(
            &server,
            case.tool,
            example_with(&case, &server, &[("{chat_id}", &id)]),
        )
        .await;
        assert!(reply.failed(), "{}: worked without an engine", case.tool);
        assert!(
            !reply.text().trim().is_empty(),
            "{}: failed without saying why",
            case.tool
        );
        // The saved chat is only changed when the error says so: either the question stays
        // saved and the error says it does, or the chat is exactly as before.
        let messages = chat_of(&server, &id).await["messages"].to_string();
        if reply.text().contains("remain saved") {
            if case.tool == "send_saved_chat" {
                assert!(messages.contains("Say hi."), "question lost: {messages}");
            }
        } else {
            assert!(
                !messages.contains("Say hi.") && messages.contains("Hello."),
                "{}: changed the chat without saying so: {messages}",
                case.tool
            );
        }
    }
    still_answers(&server).await;
}

/// Nothing found: unknown chats, message indexes, presets, prompts and keys are readable
/// errors that name what was missing. Ids that point outside the chats folder find nothing
/// and leak nothing (the `call` helper fails on any planted secret).
#[tokio::test]
async fn part_b_nothing_found_is_reported() {
    let server = start_with(everything(true)).await;
    for case in part(Area::Chat) {
        if !case.example.contains("{chat_id}") {
            continue;
        }
        // Filled into JSON text, so the backslash is written escaped.
        for id in ["no-such-chat", "../api_keys", r"..\\hf_token"] {
            let args = example_with(&case, &server, &[("{chat_id}", id)]);
            let reply = call(&server, case.tool, args).await;
            assert!(
                reply.failed(),
                "{} accepted chat id {id:?}: {}",
                case.tool,
                reply.text()
            );
        }
        let reply = call(
            &server,
            case.tool,
            example_with(&case, &server, &[("{chat_id}", "no-such-chat")]),
        )
        .await;
        assert!(
            reply.text().contains("no-such-chat"),
            "{}: {}",
            case.tool,
            reply.text()
        );
    }
    let id = seed_chat(&server).await;
    for tool in ["edit_saved_chat_message", "remove_saved_chat_turn"] {
        let reply = call(&server, tool, json!({"id": id, "index": 9, "content": "x"})).await;
        assert!(
            reply.failed() && reply.text().contains("out of range"),
            "{tool}: {}",
            reply.text()
        );
    }
    let empty = call(&server, "create_saved_chat", json!({})).await.data()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for tool in ["redo_saved_chat", "continue_saved_chat"] {
        let reply = call(&server, tool, json!({"id": empty})).await;
        assert!(reply.failed(), "{tool} on an empty chat: {}", reply.text());
    }
    for (tool, args) in [
        ("delete_sampler_preset", json!({"name": "nope"})),
        ("delete_system_prompt", json!({"name": "nope"})),
        ("revoke_api_key", json!({"name": "nope"})),
        ("chat", json!({"prompt": "hi", "preset": "nope"})),
    ] {
        let reply = call(&server, tool, args).await;
        assert!(
            reply.failed() && reply.text().contains("nope"),
            "{tool}: {}",
            reply.text()
        );
    }
    still_answers(&server).await;
}

fn cancellable(tool: &str, args: Value) -> ClientRequest {
    ClientRequest::CallToolRequest(Request::new(request(tool, args)))
}

async fn stat(url: &str, name: &str) -> u64 {
    engine_stats_at(url).await[name].as_u64().unwrap()
}

/// Cancelling `chat` or `send_saved_chat` stops the engine request; the saved chat keeps
/// the question.
#[tokio::test]
async fn part_b_cancel_stops_the_engine_request() {
    let server = start_with(everything(true)).await;
    let url = server.engine_url.clone().unwrap();
    let id = seed_chat(&server).await;
    let jobs = [
        ("chat", json!({"prompt": "SLOW"})),
        ("send_saved_chat", json!({"id": id, "prompt": "SLOW"})),
    ];
    for (n, (tool, args)) in (1..).zip(jobs) {
        let handle = server
            .client
            .send_cancellable_request(cancellable(tool, args), PeerRequestOptions::no_options())
            .await
            .unwrap();
        wait_for("the engine request", Duration::from_secs(10), || async {
            stat(&url, "started").await >= n
        })
        .await;
        handle.cancel(Some("eval".into())).await.unwrap();
        wait_for(
            "the engine to see the cancel",
            Duration::from_secs(10),
            || async { stat(&url, "cancelled").await >= n },
        )
        .await;
    }
    let chat = chat_of(&server, &id).await;
    assert_eq!(roles(&chat), ["user", "assistant", "user", "assistant"]);
    assert_eq!(chat["messages"][2]["content"], "SLOW");
    still_answers(&server).await;
}

/// The caller goes away in the middle of `chat`: the engine request is stopped too (the
/// MCP library waits up to 5 s for running calls, then cancels them; `LONG` runs 20 s).
#[tokio::test]
async fn part_b_caller_disconnect_stops_the_engine_request() {
    let server = start_with(everything(true)).await;
    let url = server.engine_url.clone().unwrap();
    let EvalServer { _tmp, client, .. } = server;
    let _pending = client
        .send_cancellable_request(
            cancellable("chat", json!({"prompt": "LONG"})),
            PeerRequestOptions::no_options(),
        )
        .await
        .unwrap();
    wait_for("the engine request", Duration::from_secs(10), || async {
        stat(&url, "started").await >= 1
    })
    .await;
    client.cancel().await.unwrap();
    wait_for(
        "the engine to see the disconnect",
        Duration::from_secs(15),
        || async { stat(&url, "cancelled").await >= 1 },
    )
    .await;
}

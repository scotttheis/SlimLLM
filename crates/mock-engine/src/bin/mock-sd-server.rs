//! Fake `sd-server` (image engine) answering from the recorded fixtures.
//! Flags: `--listen-port <n>`, `--api-key-file <path>`; all others are ignored.
//! Behaviour by env `MOCK_SD`: ok (default), slow, oom_once, oom, exit.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Router, body::Bytes};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CAPABILITIES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/capabilities.json"
));
const SUBMITTED: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/submitted.json"
));
const BAD_REQUEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/bad_request.json"
));
const GEN_OK: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/gen_ok.jsonl"
));
const EDIT_OK: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/edit_ok.jsonl"
));
const CANCELLED: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/cancelled.json"
));
const FAILED: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../slimllm-image/tests/fixtures/failed_memory.json"
));

const KNOWN_FIELDS: &[&str] = &[
    "prompt",
    "negative_prompt",
    "width",
    "height",
    "seed",
    "batch_count",
    "embed_image_metadata",
    "ref_images",
    "sample_params",
    "lora",
    "output_format",
];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ok,
    Slow,
    OomOnce,
    Oom,
    Exit,
}

struct Job {
    lines: Vec<&'static str>,
    next: usize,
    cancelled: bool,
    fails: bool,
    done: bool,
}

struct Inner {
    key: String,
    mode: Mode,
    counter: u32,
    jobs: HashMap<String, Job>,
}

type Shared = Arc<Mutex<Inner>>;

fn json(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn unauthorized() -> Response {
    json(
        StatusCode::UNAUTHORIZED,
        r#"{"error":"unauthorized"}"#.into(),
    )
}

fn authed(st: &Shared, headers: &HeaderMap) -> bool {
    let Ok(g) = st.lock() else { return false };
    headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == g.key)
}

fn bad_request() -> Response {
    json(StatusCode::BAD_REQUEST, BAD_REQUEST.trim().into())
}

fn body_ok(body: &Bytes) -> Option<bool> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let obj = v.as_object()?;
    if !obj.contains_key("prompt") || obj.keys().any(|k| !KNOWN_FIELDS.contains(&k.as_str())) {
        return None;
    }
    let bad_lora = obj
        .get("lora")
        .and_then(|l| l.as_array())
        .is_some_and(|a| a.iter().any(|e| e["path"] == "nope.safetensors"));
    if bad_lora {
        return None;
    }
    Some(obj.get("ref_images").is_some_and(|r| !r.is_null()))
}

async fn capabilities(State(st): State<Shared>, headers: HeaderMap) -> Response {
    if !authed(&st, &headers) {
        return unauthorized();
    }
    json(StatusCode::OK, CAPABILITIES.trim().into())
}

async fn img_gen(State(st): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if !authed(&st, &headers) {
        return unauthorized();
    }
    let Some(edit) = body_ok(&body) else {
        return bad_request();
    };
    let Ok(mut g) = st.lock() else {
        return json(StatusCode::INTERNAL_SERVER_ERROR, "{}".into());
    };
    if g.jobs.values().any(|j| !j.done && !j.cancelled) {
        return json(
            StatusCode::TOO_MANY_REQUESTS,
            r#"{"error":"too many pending jobs"}"#.into(),
        );
    }
    let n = g.counter;
    g.counter += 1;
    let fails = g.mode == Mode::Oom || (g.mode == Mode::OomOnce && n == 0);
    let id = format!("job_mock_{n:08}");
    let src = if edit { EDIT_OK } else { GEN_OK };
    let lines = src.lines().filter(|l| !l.trim().is_empty()).collect();
    g.jobs.insert(
        id.clone(),
        Job {
            lines,
            next: 0,
            cancelled: false,
            fails,
            done: false,
        },
    );
    let old = SUBMITTED.trim().replace("job_1a2630df733_00000000", &id);
    json(StatusCode::ACCEPTED, old)
}

async fn job(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized();
    }
    let (mode, delay) = {
        let Ok(g) = st.lock() else {
            return json(StatusCode::INTERNAL_SERVER_ERROR, "{}".into());
        };
        (g.mode, g.mode == Mode::Slow)
    };
    if mode == Mode::Exit {
        std::process::exit(3);
    }
    if delay {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let Ok(mut g) = st.lock() else {
        return json(StatusCode::INTERNAL_SERVER_ERROR, "{}".into());
    };
    let Some(j) = g.jobs.get_mut(&id) else {
        return json(StatusCode::NOT_FOUND, r#"{"error":"no such job"}"#.into());
    };
    if j.cancelled {
        return json(StatusCode::OK, CANCELLED.trim().into());
    }
    if j.fails {
        j.done = true;
        return json(StatusCode::OK, FAILED.trim().into());
    }
    let last = j.lines.len().saturating_sub(1);
    let line = j.lines.get(j.next.min(last)).copied().unwrap_or("{}");
    if j.next >= last {
        j.done = true;
    } else {
        j.next += 1;
    }
    json(StatusCode::OK, line.into())
}

async fn cancel(State(st): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !authed(&st, &headers) {
        return unauthorized();
    }
    let Ok(mut g) = st.lock() else {
        return json(StatusCode::INTERNAL_SERVER_ERROR, "{}".into());
    };
    match g.jobs.get_mut(&id) {
        Some(j) => {
            j.cancelled = true;
            json(StatusCode::OK, r#"{"cancel_requested":true}"#.into())
        }
        None => json(StatusCode::NOT_FOUND, r#"{"error":"no such job"}"#.into()),
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut port = 0u16;
    let mut key_file = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--listen-port" => {
                port = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0);
                i += 1;
            }
            "--api-key-file" => {
                key_file = args.get(i + 1).cloned();
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    let key = match key_file {
        Some(p) => std::fs::read_to_string(p)?.trim().to_string(),
        None => String::new(),
    };
    let mode = match std::env::var("MOCK_SD").as_deref() {
        Ok("slow") => Mode::Slow,
        Ok("oom_once") => Mode::OomOnce,
        Ok("oom") => Mode::Oom,
        Ok("exit") => Mode::Exit,
        _ => Mode::Ok,
    };
    let st: Shared = Arc::new(Mutex::new(Inner {
        key,
        mode,
        counter: 0,
        jobs: HashMap::new(),
    }));
    let app = Router::new()
        .route("/sdcpp/v1/capabilities", get(capabilities))
        .route("/sdcpp/v1/img_gen", post(img_gen))
        .route("/sdcpp/v1/jobs/{id}", get(job))
        .route("/sdcpp/v1/jobs/{id}/cancel", post(cancel))
        .with_state(st);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    axum::serve(listener, app).await
}

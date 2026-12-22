//! `POST /v1/embeddings` for tests (Phase 12): deterministic vectors without a model. Each word
//! (lower-cased, letters and digits only) is hashed into one of [`DIMENSIONS`] slots and the
//! vector is normalised, so texts that share words point the same way and search can be
//! tested.

use axum::Json;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// Length of every mock vector.
pub const DIMENSIONS: usize = 64;

/// Inputs containing this word make the reply take 20 s (cancel tests); the request counts in
/// `/mock/stats` as `started`, and as `cancelled` when the caller drops it before the end.
pub const SLOW_WORD: &str = "SLOWEMBED";

pub(crate) async fn embeddings(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    Json(body): Json<Value>,
) -> Response {
    state
        .started
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if body.to_string().contains(SLOW_WORD) {
        let mut guard = crate::CancelGuard {
            cancelled: state.cancelled.clone(),
            finished: false,
        };
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        guard.disarm();
    }
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(crate::MOCK_MODEL_ID)
        .to_owned();
    let inputs: Vec<String> = match body.get("input") {
        Some(Value::String(text)) => vec![text.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!({"error": {"message": "input must be a string or a list of strings"}})),
            )
                .into_response();
        }
    };
    let data: Vec<Value> = inputs
        .iter()
        .enumerate()
        .map(|(index, text)| json!({"object": "embedding", "index": index, "embedding": vector(text)}))
        .collect();
    Json(json!({"object": "list", "model": model, "data": data})).into_response()
}

/// The mock vector of `text`.
#[must_use]
pub fn vector(text: &str) -> Vec<f32> {
    let mut v = vec![0.0f32; DIMENSIONS];
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let word = word.to_lowercase();
        let slot = word.bytes().fold(2_166_136_261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16_777_619)
        });
        v[slot as usize % DIMENSIONS] += 1.0;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

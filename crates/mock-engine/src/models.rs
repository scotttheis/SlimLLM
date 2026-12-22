//! Router-style model state: two listed models, one loaded at a time (`--models-max 1`).

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::{AppState, MOCK_MODEL_2_ID, MOCK_MODEL_ID, now_secs};

/// Which listed model is loaded, like the router with `--models-max 1`.
pub(crate) struct ModelState {
    loaded: String,
    loading: bool,
}

impl Default for ModelState {
    fn default() -> Self {
        Self {
            loaded: MOCK_MODEL_ID.to_owned(),
            loading: false,
        }
    }
}

impl AppState {
    fn model_state(&self) -> std::sync::MutexGuard<'_, ModelState> {
        self.models
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn is_loaded(&self, model: &str) -> bool {
        self.model_state().loaded == model
    }

    /// A request for the other listed model unloads the current one and loads it, taking
    /// `load_delay`. Unknown model names are answered without loading (lenient test tool).
    pub(crate) async fn switch_to(&self, model: &str) {
        if ![MOCK_MODEL_ID, MOCK_MODEL_2_ID].contains(&model) {
            return;
        }
        {
            let mut state = self.model_state();
            if state.loaded == model && !state.loading {
                return;
            }
            state.loaded = model.to_owned();
            state.loading = true;
        }
        tokio::time::sleep(self.load_delay).await;
        self.model_state().loading = false;
    }
}

pub(crate) async fn models(State(state): State<AppState>) -> Json<Value> {
    let (loaded, loading) = {
        let models = state.model_state();
        (models.loaded.clone(), models.loading)
    };
    let data: Vec<Value> = [MOCK_MODEL_ID, MOCK_MODEL_2_ID]
        .into_iter()
        .map(|id| {
            let status = match (id == loaded, loading) {
                (true, false) => "loaded",
                (true, true) => "loading",
                (false, _) => "unloaded",
            };
            json!({
                "id": id,
                "aliases": [],
                "tags": [],
                "object": "model",
                "owned_by": "llamacpp",
                "created": now_secs(),
                "status": {"value": status, "args": ["mock-engine"]},
                "architecture": {"input_modalities": ["text"], "output_modalities": ["text"]},
                "context_length": 4096
            })
        })
        .collect();
    Json(json!({"object": "list", "data": data}))
}

/// `GET /props`: the context size of a model.
pub(crate) async fn props() -> Json<Value> {
    Json(json!({"default_generation_settings": {"n_ctx": 4096}}))
}

/// `POST /models/load`: starts the switch in the background and answers at once, like the
/// router (task 2.3). Unknown ids get 400.
pub(crate) async fn load(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> (axum::http::StatusCode, Json<Value>) {
    let model = body["model"].as_str().unwrap_or("").to_owned();
    if ![MOCK_MODEL_ID, MOCK_MODEL_2_ID].contains(&model.as_str()) {
        return unknown(&model);
    }
    if state.is_loaded(&model) {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(
                json!({"error": {"code": 400, "message": "model is already running",
                                  "type": "invalid_request_error"}}),
            ),
        );
    }
    tokio::spawn(async move { state.switch_to(&model).await });
    (axum::http::StatusCode::OK, Json(json!({"success": true})))
}

/// `POST /models/unload`: no model is loaded afterwards. A known model that is not loaded
/// gets 400 "model is not running", as the real router answers (seen in 14.4).
pub(crate) async fn unload(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> (axum::http::StatusCode, Json<Value>) {
    let model = body["model"].as_str().unwrap_or("");
    if ![MOCK_MODEL_ID, MOCK_MODEL_2_ID].contains(&model) {
        return unknown(model);
    }
    let mut models = state.model_state();
    if models.loaded != model {
        return (
            axum::http::StatusCode::BAD_REQUEST,
            Json(
                json!({"error": {"code": 400, "message": "model is not running",
                                  "type": "invalid_request_error"}}),
            ),
        );
    }
    models.loaded.clear();
    models.loading = false;
    (axum::http::StatusCode::OK, Json(json!({"success": true})))
}

fn unknown(model: &str) -> (axum::http::StatusCode, Json<Value>) {
    (
        axum::http::StatusCode::BAD_REQUEST,
        Json(
            json!({"error": {"code": 400, "message": format!("model not found: {model}"),
                              "type": "invalid_request_error"}}),
        ),
    )
}

//! The client for the running llama-server router.

use super::*;

/// The router's refusal to load a model it already has.
pub(super) const ALREADY_RUNNING: &str = "model is already running";

/// The router's answer to unloading a model that is not loaded.
pub(super) const NOT_RUNNING: &str = "model is not running";

/// HTTP client for the router's own endpoints.
pub struct RouterClient {
    base_url: String,
    api_key: Option<String>,
    http: reqwest::Client,
}

impl RouterClient {
    pub fn new(base_url: impl Into<String>, api_key: Option<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|error| Error::Message(format!("cannot create HTTP client: {error}")))?;
        Ok(Self {
            base_url: base_url.into(),
            api_key,
            http,
        })
    }

    /// True when `GET /health` answers 200.
    pub async fn healthy(&self) -> bool {
        self.http
            .get(format!("{}/health", self.base_url))
            .send()
            .await
            .is_ok_and(|response| response.status() == reqwest::StatusCode::OK)
    }

    /// `GET /models`: every model the router knows, with its load status.
    pub async fn models(&self) -> Result<Vec<ModelEntry>> {
        let mut request = self.http.get(format!("{}/models", self.base_url));
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .map_err(|error| Error::Message(format!("cannot reach the engine: {error}")))?;
        let status = response.status();
        let body: Value = response.json().await.map_err(|error| {
            Error::Message(format!(
                "unexpected answer from GET /models ({status}): {error}"
            ))
        })?;
        if !status.is_success() {
            return Err(Error::Message(format!(
                "GET /models returned {status}: {body}"
            )));
        }
        Ok(parse_router_models(&body))
    }
}

impl RouterClient {
    /// `POST /models/load`: the router starts loading the model and answers at once
    /// (task 2.3); `models()` shows `loading`, then `loaded`.
    pub async fn load(&self, model: &str) -> Result<()> {
        self.post_model("load", model).await
    }

    /// `POST /models/unload`: frees the model's memory; also answers at once.
    pub async fn unload(&self, model: &str) -> Result<()> {
        self.post_model("unload", model).await
    }

    /// Whether `model` is answering right now, and its request counters, to tell whether
    /// anyone used it since the last look. Never loads it.
    pub async fn activity(&self, model: &str) -> Result<(bool, String)> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/slots", self.base_url),
            [("model", model), ("autoload", "false")],
        )
        .map_err(|error| Error::Message(format!("bad engine address: {error}")))?;
        let body = self.json(self.http.get(url), "GET /slots").await?;
        Ok(slot_activity(&body))
    }

    /// Tokens that fit in `model`'s context, per request.
    pub async fn context_size(&self, model: &str) -> Result<u64> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/props", self.base_url),
            [("model", model)],
        )
        .map_err(|error| Error::Message(format!("bad engine address: {error}")))?;
        let request = self.http.get(url);
        let body = self.json(request, "GET /props").await?;
        body["default_generation_settings"]["n_ctx"]
            .as_u64()
            .ok_or_else(|| Error::Message("the engine did not report a context size".into()))
    }

    /// How many tokens `text` is for `model`.
    pub async fn count_tokens(&self, model: &str, text: &str) -> Result<u64> {
        let request = self
            .http
            .post(format!("{}/tokenize", self.base_url))
            .json(&serde_json::json!({"model": model, "content": text}));
        let body = self.json(request, "POST /tokenize").await?;
        body["tokens"]
            .as_array()
            .map(|tokens| tokens.len() as u64)
            .ok_or_else(|| Error::Message("the engine did not return tokens".into()))
    }

    async fn json(&self, mut request: reqwest::RequestBuilder, what: &str) -> Result<Value> {
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .map_err(|error| Error::Message(format!("cannot reach the engine: {error}")))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Error::Message(format!(
                "{what} returned {status}: {}",
                body.trim()
            )));
        }
        serde_json::from_str(&body)
            .map_err(|error| Error::Message(format!("{what}: bad answer: {error}")))
    }

    async fn post_model(&self, action: &str, model: &str) -> Result<()> {
        let mut request = self
            .http
            .post(format!("{}/models/{action}", self.base_url))
            .json(&serde_json::json!({"model": model}));
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .map_err(|error| Error::Message(format!("cannot reach the engine: {error}")))?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        // Loading what is already loaded (or loading) is what was asked for.
        if action == "load" && body.contains(ALREADY_RUNNING) {
            return Ok(());
        }
        // Likewise unloading what is not loaded (the router answers 400; found in 14.4).
        if action == "unload" && body.contains(NOT_RUNNING) {
            return Ok(());
        }
        if !status.is_success() {
            return Err(Error::Message(format!(
                "POST /models/{action} returned {status}: {}",
                body.trim()
            )));
        }
        Ok(())
    }
}

/// Parses the `GET /models` body recorded in task 2.3 (`data[].id`, `data[].status.value`).
/// Image models and multi-model folders are left out (see [`router_entry_is_chat`]).
pub fn parse_router_models(body: &Value) -> Vec<ModelEntry> {
    body.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|model| router_entry_is_chat(model))
        .filter_map(|model| {
            Some(ModelEntry {
                id: model.get("id")?.as_str()?.to_owned(),
                status: model
                    .pointer("/status/value")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                size_bytes: None,
            })
        })
        .collect()
}

/// `GET /slots` as (any slot busy, the request number of every slot).
fn slot_activity(body: &Value) -> (bool, String) {
    let slots = body.as_array().map_or(&[][..], Vec::as_slice);
    let busy = slots
        .iter()
        .any(|s| s["is_processing"] == Value::Bool(true));
    let seen: Vec<String> = slots.iter().map(|s| s["id_task"].to_string()).collect();
    (busy, seen.join(","))
}

#[cfg(test)]
mod slot_tests {
    use super::slot_activity;

    #[test]
    fn a_busy_slot_or_a_new_request_number_shows_use() {
        let idle = serde_json::json!([{"is_processing": false, "id_task": 5}]);
        let busy = serde_json::json!([{"is_processing": true, "id_task": 6}]);
        assert_eq!(slot_activity(&idle), (false, "5".to_owned()));
        assert_eq!(slot_activity(&busy), (true, "6".to_owned()));
    }
}

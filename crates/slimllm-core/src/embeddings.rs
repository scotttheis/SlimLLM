//! Embeddings from the engine (Phase 12): `POST /v1/embeddings`, llama-server's
//! OpenAI-compatible endpoint. The model must be an embedding model loaded in embedding mode
//! (`embedding = true` in its `[[profile]]`, see docs/EMBEDDINGS.md). Like the chat client
//! this talks to llama-server directly (the project plan 1.3.3).

use std::time::Duration;

use serde_json::{Value, json};

use crate::client::ClientSettings;
use crate::{Error, Result};

/// Texts sent per request.
pub const BATCH: usize = 32;

pub struct EmbedClient {
    base_url: String,
    api_key: Option<String>,
    http: reqwest::Client,
}

impl EmbedClient {
    pub fn new(settings: &ClientSettings) -> Result<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| Error::Message(format!("cannot create HTTP client: {error}")))?;
        Ok(Self {
            base_url: settings.base_url.clone(),
            api_key: settings.api_key.clone(),
            http,
        })
    }

    /// One vector per text, in order. `model` is the engine's model id (the router loads it).
    pub async fn embed(&self, model: &str, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            vectors.extend(self.embed_batch(model, batch).await?);
        }
        Ok(vectors)
    }

    async fn embed_batch(&self, model: &str, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let url = format!("{}/v1/embeddings", self.base_url);
        let mut builder = self
            .http
            .post(&url)
            .json(&json!({"model": model, "input": texts}));
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let response = builder.send().await.map_err(|error| {
            Error::Message(format!(
                "cannot reach the server at {}: {error}",
                self.base_url
            ))
        })?;
        let status = response.status();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let message = body["error"]["message"]
                .as_str()
                .unwrap_or("no details")
                .to_owned();
            return Err(Error::Message(format!(
                "the engine answered {status} for embeddings: {message}. The model must be an \
                 embedding model with `embedding = true` in its [[profile]] (docs/EMBEDDINGS.md)."
            )));
        }
        parse(&body, texts.len())
    }
}

/// Reads `{"data":[{"index":i,"embedding":[...]}]}` in index order.
pub fn parse(body: &Value, expected: usize) -> Result<Vec<Vec<f32>>> {
    let bad = |why: &str| Error::Message(format!("unexpected embeddings answer: {why}"));
    let items = body["data"].as_array().ok_or_else(|| bad("no data list"))?;
    let mut rows: Vec<(usize, Vec<f32>)> = items
        .iter()
        .enumerate()
        .map(|(position, item)| {
            let index = item["index"]
                .as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .unwrap_or(position);
            let vector = item["embedding"]
                .as_array()
                .ok_or_else(|| bad("an item has no embedding"))?
                .iter()
                .map(|x| {
                    x.as_f64()
                        .map(|x| x as f32)
                        .ok_or_else(|| bad("not a number"))
                })
                .collect::<Result<Vec<f32>>>()?;
            Ok((index, vector))
        })
        .collect::<Result<_>>()?;
    rows.sort_by_key(|(index, _)| *index);
    if rows.len() != expected {
        return Err(bad(&format!("{} vectors for {expected} texts", rows.len())));
    }
    Ok(rows.into_iter().map(|(_, v)| v).collect())
}

/// Cosine similarity; 0 for empty or mismatched vectors.
#[must_use]
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

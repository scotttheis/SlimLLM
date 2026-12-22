//! HTTP client for the picture engine (the image design notes `Submit` / `Follow` / `Cancel`).

use std::time::{Duration, Instant};

use reqwest::StatusCode;

use crate::api::{Cancel, Progress};
use crate::error::{ImageError, Result};
use crate::progress::ProgressMap;
use crate::wire::{JobAnswer, SubmitBody, Submitted};

/// How a finished job ended (when it did not fail the call itself).
#[derive(Debug, PartialEq, Eq)]
pub enum Followed {
    Done(Vec<u8>),
    Failed(String),
}

/// Polling rhythm; tests shorten it.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub poll: Duration,
    /// How long a cancelled job may keep running before the caller must kill the process.
    pub stop_limit: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            poll: Duration::from_millis(250),
            stop_limit: Duration::from_secs(15),
        }
    }
}

const LOST_AFTER: u32 = 3;

pub struct SdClient {
    http: reqwest::Client,
    base: String,
    key: String,
    timing: Timing,
}

fn lost() -> ImageError {
    ImageError::Engine("lost the connection to the image engine".into())
}

/// Without the address: the text reaches the person and MCP callers, the port must not.
fn io_err(e: reqwest::Error) -> ImageError {
    let e = e.without_url();
    ImageError::Engine(format!("cannot reach the image engine: {e}"))
}

impl SdClient {
    pub fn new(base_url: &str, key: &str) -> Result<SdClient> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .no_proxy()
            .build()
            .map_err(|e| ImageError::Engine(format!("cannot set up the HTTP client: {e}")))?;
        Ok(SdClient {
            http,
            base: base_url.trim_end_matches('/').to_string(),
            key: key.to_string(),
            timing: Timing::default(),
        })
    }

    pub fn with_timing(mut self, timing: Timing) -> Self {
        self.timing = timing;
        self
    }

    fn url(&self, path: &str) -> String {
        format!("{}/sdcpp/v1/{path}", self.base)
    }

    pub async fn ready(&self) -> Result<()> {
        let r = self
            .http
            .get(self.url("capabilities"))
            .header("X-Api-Key", &self.key)
            .send()
            .await
            .map_err(io_err)?;
        if r.status() == StatusCode::OK {
            Ok(())
        } else {
            Err(ImageError::Engine(format!(
                "the image engine answered {}",
                r.status()
            )))
        }
    }

    pub async fn submit(&self, body: &SubmitBody) -> Result<String> {
        let r = self
            .http
            .post(self.url("img_gen"))
            .header("X-Api-Key", &self.key)
            .json(body)
            .send()
            .await
            .map_err(io_err)?;
        match r.status() {
            StatusCode::ACCEPTED | StatusCode::OK => {
                let s: Submitted = r.json().await.map_err(io_err)?;
                if s.id.is_empty() {
                    return Err(ImageError::Engine("the engine sent no job id".into()));
                }
                Ok(s.id)
            }
            StatusCode::TOO_MANY_REQUESTS => Err(ImageError::Busy),
            StatusCode::UNAUTHORIZED => Err(ImageError::Engine(
                "the image engine refused the key".into(),
            )),
            StatusCode::BAD_REQUEST => {
                let text = r.text().await.unwrap_or_default();
                Err(ImageError::Engine(error_text(&text)))
            }
            other => Err(ImageError::Engine(format!(
                "the image engine answered {other}"
            ))),
        }
    }

    pub async fn job(&self, id: &str) -> Result<JobAnswer> {
        let r = self
            .http
            .get(self.url(&format!("jobs/{id}")))
            .header("X-Api-Key", &self.key)
            .send()
            .await
            .map_err(io_err)?;
        if !r.status().is_success() {
            return Err(ImageError::Engine(format!(
                "the image engine answered {}",
                r.status()
            )));
        }
        r.json().await.map_err(io_err)
    }

    pub async fn cancel(&self, id: &str) -> Result<()> {
        let r = self
            .http
            .post(self.url(&format!("jobs/{id}/cancel")))
            .header("X-Api-Key", &self.key)
            .send()
            .await
            .map_err(io_err)?;
        if r.status().is_success() {
            Ok(())
        } else {
            Err(ImageError::Engine(format!(
                "the image engine answered {}",
                r.status()
            )))
        }
    }

    /// Polls until the job ends. After `cancel` is set the cancel call is sent once and the
    /// job is still followed; the result is then `Cancelled` whatever the engine finished with.
    pub async fn follow(
        &self,
        id: &str,
        cancel: &Cancel,
        on_progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<Followed> {
        let mut map = ProgressMap::new();
        let mut cancel_sent: Option<Instant> = None;
        let mut misses = 0u32;
        loop {
            if cancel.is_cancelled() && cancel_sent.is_none() {
                let _ = self.cancel(id).await;
                cancel_sent = Some(Instant::now());
            }
            if let Some(at) = cancel_sent
                && at.elapsed() >= self.timing.stop_limit
            {
                return Err(ImageError::Engine("did not stop".into()));
            }
            match self.job(id).await {
                Err(_) => {
                    misses += 1;
                    if misses >= LOST_AFTER {
                        return Err(lost());
                    }
                }
                Ok(answer) => {
                    misses = 0;
                    match answer.status.as_str() {
                        "cancelled" => return Err(ImageError::Cancelled),
                        "completed" => {
                            if cancel_sent.is_some() {
                                return Err(ImageError::Cancelled);
                            }
                            on_progress_of(&mut map, &answer, on_progress);
                            return match answer.picture() {
                                Some(png) => Ok(Followed::Done(png)),
                                None => Ok(Followed::Failed(
                                    "the engine finished without a picture".into(),
                                )),
                            };
                        }
                        "failed" => {
                            if cancel_sent.is_some() {
                                return Err(ImageError::Cancelled);
                            }
                            let msg = answer
                                .error
                                .and_then(|e| e.message)
                                .unwrap_or_else(|| "the engine failed".into());
                            return Ok(Followed::Failed(msg));
                        }
                        _ => on_progress_of(&mut map, &answer, on_progress),
                    }
                }
            }
            tokio::time::sleep(self.timing.poll).await;
        }
    }
}

fn on_progress_of(
    map: &mut ProgressMap,
    answer: &JobAnswer,
    on_progress: &(dyn Fn(Progress) + Send + Sync),
) {
    if let Some(p) = map.update(answer) {
        on_progress(p);
    }
}

/// The engine's 400 body is `{"error": ...}` or `{"error":{"message": ...}}`; fall back to the text.
fn error_text(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let e = &v["error"];
    e.as_str()
        .or_else(|| e["message"].as_str())
        .or_else(|| v["message"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let t = body.trim();
            if t.is_empty() {
                "the engine refused the request".into()
            } else {
                t.chars().take(300).collect()
            }
        })
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod client_tests;

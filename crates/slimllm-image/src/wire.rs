//! The engine's HTTP JSON (the image design notes `Submit` / `Follow`).

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::{api::Request, bundle::Generation};

#[derive(Clone, Debug, Serialize)]
pub struct Guidance {
    pub txt_cfg: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct SampleParams {
    pub sample_method: String,
    pub sample_steps: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom_sigmas: Vec<f32>,
    pub guidance: Guidance,
}

#[derive(Clone, Debug, Serialize)]
pub struct LoraEntry {
    pub path: String,
    pub multiplier: f32,
}

/// Body of `POST /sdcpp/v1/img_gen`.
#[derive(Clone, Debug, Serialize)]
pub struct SubmitBody {
    pub prompt: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub negative_prompt: String,
    pub width: u32,
    pub height: u32,
    pub seed: u32,
    pub batch_count: u32,
    pub embed_image_metadata: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ref_images: Vec<String>,
    pub sample_params: SampleParams,
    pub lora: Vec<LoraEntry>,
    pub output_format: String,
}

impl SubmitBody {
    pub fn new(request: &Request, generation: &Generation) -> Self {
        SubmitBody {
            prompt: request.prompt.clone(),
            negative_prompt: generation.negative_prompt.clone(),
            width: request.size.width,
            height: request.size.height,
            seed: request.seed,
            batch_count: 1,
            embed_image_metadata: false,
            ref_images: request
                .refs
                .iter()
                .map(|r| STANDARD.encode(&r.png))
                .collect(),
            sample_params: SampleParams {
                sample_method: generation.sampler.clone(),
                sample_steps: generation.steps,
                custom_sigmas: generation.custom_sigmas.clone(),
                guidance: Guidance {
                    txt_cfg: generation.txt_cfg,
                },
            },
            lora: (!generation.lora_file.is_empty())
                .then(|| LoraEntry {
                    path: generation.lora_file.clone(),
                    multiplier: generation.lora_multiplier,
                })
                .into_iter()
                .collect(),
            output_format: "png".into(),
        }
    }
}

/// 202 answer of the submit call.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Submitted {
    #[serde(default)]
    pub id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct JobProgress {
    #[serde(default)]
    pub stage: Option<String>,
    #[serde(default)]
    pub completed: Option<u64>,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Image {
    #[serde(default)]
    pub b64_json: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct JobResult {
    #[serde(default)]
    pub images: Vec<Image>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct JobError {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// `GET /sdcpp/v1/jobs/{id}`; `status` is queued, generating, completed, failed or cancelled.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct JobAnswer {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub progress: Option<JobProgress>,
    #[serde(default)]
    pub result: Option<JobResult>,
    #[serde(default)]
    pub error: Option<JobError>,
}

impl JobAnswer {
    /// The first finished picture, decoded; `None` when absent or not valid base64.
    pub fn picture(&self) -> Option<Vec<u8>> {
        let text = self.result.as_ref()?.images.first()?.b64_json.as_deref()?;
        STANDARD.decode(text).ok()
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod wire_tests;

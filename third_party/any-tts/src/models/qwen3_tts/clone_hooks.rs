//! Hooks for externally assembled Qwen prompts `[1, prompt_len, H]`.

use super::*;

/// Scalar token IDs used to build text/codec embeddings `[1, len, H]`.
#[derive(Debug, Clone, Copy)]
pub struct CloneSpecialIds {
    /// Text beginning token (scalar).
    pub tts_bos: u32,
    /// Text ending token (scalar).
    pub tts_eos: u32,
    /// Text padding token (scalar).
    pub tts_pad: u32,
    /// Codec thinking token (scalar).
    pub codec_think: u32,
    /// Codec no-thinking token (scalar).
    pub codec_nothink: u32,
    /// Codec thinking beginning token (scalar).
    pub codec_think_bos: u32,
    /// Codec thinking ending token (scalar).
    pub codec_think_eos: u32,
    /// Codec padding token (scalar).
    pub codec_pad: u32,
    /// Codec beginning token (scalar).
    pub codec_bos: u32,
}

/// Scalar generation controls for output codes `[frames, 16]`.
#[derive(Debug, Clone, Copy)]
pub struct CodeGenOptions {
    /// Maximum generated frames (scalar).
    pub max_tokens: usize,
    /// Group-zero temperature; nonpositive values use argmax (scalar).
    pub temperature: f64,
    /// Group-zero top-k; zero disables filtering (scalar).
    pub top_k: usize,
    /// Remaining-group temperature; nonpositive values use argmax (scalar).
    pub sub_temperature: f64,
    /// Remaining-group top-k; zero disables filtering (scalar).
    pub sub_top_k: usize,
    /// Remaining-group nucleus probability in `(0, 1]` (scalar).
    pub sub_top_p: f32,
}

impl Default for CodeGenOptions {
    fn default() -> Self {
        Self {
            max_tokens: 2048,
            temperature: 0.9,
            top_k: 50,
            sub_temperature: 0.9,
            sub_top_k: 50,
            sub_top_p: 1.0,
        }
    }
}

impl Qwen3TtsModel {
    /// Return the scalar model type (`base`, `custom_voice`, or `voice_design`).
    pub fn tts_model_type(&self) -> &str {
        &self.config.tts_model_type
    }

    /// Return scalar `H` for prompt/hidden tensors `[1, len, H]`.
    pub fn hidden_size(&self) -> usize {
        self.config.talker_config.hidden_size
    }

    /// Return the compute dtype of hidden tensors `[1, len, H]`.
    pub fn compute_dtype(&self) -> DType {
        self.dtype
    }

    /// Return the scalar number of codec groups in `[frames, groups]`.
    pub fn num_code_groups(&self) -> usize {
        self.config.talker_config.num_code_groups
    }

    /// Resolve a normalized language to a scalar codec ID; auto/unknown return `None`.
    pub fn language_id(&self, language: &str) -> Option<u32> {
        let normalized = self.normalize_language(language.trim());
        self.config
            .talker_config
            .codec_language_id
            .get(&normalized)
            .copied()
    }

    /// Tokenize the supplied template unchanged to token IDs `[len]`.
    pub fn tokenize_template(&self, template: &str) -> Result<Vec<u32>, TtsError> {
        let asset = self
            .files
            .tokenizer
            .as_ref()
            .ok_or_else(|| TtsError::FileMissing("Qwen text tokenizer".into()))?;
        TextTokenizer::from_asset(asset)?.encode(template)
    }

    /// Project text IDs `[len]` to compute-dtype embeddings `[1, len, H]`.
    pub fn text_hidden(&self, ids: &[u32]) -> Result<Tensor, TtsError> {
        let ids = Tensor::new(ids, &self.device)?.unsqueeze(0)?;
        self.talker
            .lock()
            .map_err(|_| lock_error("talker"))?
            .embed_text(&ids)?
            .to_dtype(self.dtype)
            .map_err(TtsError::ComputeError)
    }

    /// Embed group-zero codec IDs `[len]` as compute-dtype `[1, len, H]`.
    pub fn codec_hidden(&self, ids: &[u32]) -> Result<Tensor, TtsError> {
        let ids = Tensor::new(ids, &self.device)?.unsqueeze(0)?;
        self.talker
            .lock()
            .map_err(|_| lock_error("talker"))?
            .embed_codec(&ids)?
            .to_dtype(self.dtype)
            .map_err(TtsError::ComputeError)
    }

    /// Embed codec `group` in `1..num_code_groups`, IDs `[len]` to compute `[1, len, H]`.
    pub fn code_group_hidden(&self, group: usize, ids: &[u32]) -> Result<Tensor, TtsError> {
        let cp = self
            .code_predictor
            .as_ref()
            .ok_or_else(|| TtsError::ModelError("Qwen code predictor not loaded".into()))?;
        let ids = Tensor::new(ids, &self.device)?.unsqueeze(0)?;
        cp.lock()
            .map_err(|_| lock_error("code predictor"))?
            .embed_group(group, &ids)?
            .to_dtype(self.dtype)
            .map_err(TtsError::ComputeError)
    }

    /// Return the nine scalar special IDs used in hidden tensors `[1, len, H]`.
    pub fn special_ids(&self) -> CloneSpecialIds {
        let tc = &self.config.talker_config;
        CloneSpecialIds {
            tts_bos: self.config.tts_bos_token_id,
            tts_eos: self.config.tts_eos_token_id,
            tts_pad: self.config.tts_pad_token_id,
            codec_think: tc.codec_think_id.unwrap_or(2154),
            codec_nothink: tc.codec_nothink_id.unwrap_or(2155),
            codec_think_bos: tc.codec_think_bos_id.unwrap_or(2156),
            codec_think_eos: tc.codec_think_eos_id.unwrap_or(2157),
            codec_pad: tc.codec_pad_id.unwrap_or(2148),
            codec_bos: tc.codec_bos_id.unwrap_or(2149),
        }
    }

    /// Generate codes `[frames, 16]` from compute-dtype `prefill` `[1, P, H]`,
    /// `trailing` `[1, T, H]`, and `tts_pad` `[H]`, restoring predictor settings.
    pub fn generate_codes_from_prompt(
        &self,
        prefill: &Tensor,
        trailing: &Tensor,
        tts_pad: &Tensor,
        options: &CodeGenOptions,
    ) -> Result<Vec<[u32; 16]>, TtsError> {
        self.require_clone_groups()?;
        let h = self.hidden_size();
        let (batch, len, hidden) = prefill.dims3()?;
        let (text_batch, _, text_hidden) = trailing.dims3()?;
        if batch != 1
            || len == 0
            || hidden != h
            || text_batch != 1
            || text_hidden != h
            || tts_pad.dims() != [h]
        {
            return Err(TtsError::ConfigError(
                "clone prompt shapes must be [1,P,H], [1,T,H], [H]".into(),
            ));
        }
        if options.max_tokens == 0
            || !options.temperature.is_finite()
            || !options.sub_temperature.is_finite()
            || !options.sub_top_p.is_finite()
            || !(0.0 < options.sub_top_p && options.sub_top_p <= 1.0)
        {
            return Err(TtsError::ConfigError(
                "invalid clone generation sampling controls".into(),
            ));
        }
        let pad = tts_pad.reshape((1, 1, h))?;
        // Match the ordinary synthesis lock order: talker, then code predictor.
        let mut talker = self.talker.lock().map_err(|_| lock_error("talker"))?;
        let cp = self
            .code_predictor
            .as_ref()
            .ok_or_else(|| TtsError::ModelError("Qwen code predictor not loaded".into()))?;
        let mut cp = cp.lock().map_err(|_| lock_error("code predictor"))?;
        let result = cp.with_sampling(
            options.sub_temperature,
            options.sub_top_k,
            options.sub_top_p,
            |active| {
                let mut predict = |past: &Tensor, token, embed: &Tensor, device: &Device| {
                    active.predict_step_and_sum(past, token, embed, device)
                };
                let generation = TalkerGenerationConfig::new(
                    options.max_tokens,
                    options.temperature,
                    options.top_k,
                )
                .with_pad_after_trailing(&pad)
                .with_predict_and_sum_fn(&mut predict);
                talker.generate(prefill, trailing, generation)
            },
        );
        talker.clear_cache();
        let (group_zero, remaining) = result?;
        if group_zero.is_empty() || group_zero.len() != remaining.len() {
            return Err(TtsError::ModelError(
                "Qwen generated no complete codec frames".into(),
            ));
        }
        group_zero
            .into_iter()
            .zip(remaining)
            .map(|(zero, groups)| {
                if groups.len() != 15 {
                    return Err(TtsError::ModelError(
                        "Qwen code predictor must produce 15 remaining groups".into(),
                    ));
                }
                let mut frame = [0; 16];
                frame[0] = zero;
                frame[1..].copy_from_slice(&groups);
                Ok(frame)
            })
            .collect()
    }

    /// Decode frame-major codes `[frames, 16]` to mono F32 samples `[N]` at 24 kHz.
    pub fn decode_codes(&self, codes: &[[u32; 16]]) -> Result<Vec<f32>, TtsError> {
        self.require_clone_groups()?;
        if codes.is_empty() {
            return Err(TtsError::ModelError(
                "cannot decode empty Qwen codes".into(),
            ));
        }
        let data: Vec<u32> = codes.iter().flatten().copied().collect();
        let codes = Tensor::from_vec(data, (codes.len(), 16), &self.device)?
            .transpose(0, 1)?
            .unsqueeze(0)?
            .contiguous()?;
        self.decode_to_audio(&codes)
    }

    fn require_clone_groups(&self) -> Result<(), TtsError> {
        if self.num_code_groups() != 16
            || self
                .config
                .talker_config
                .code_predictor_config
                .as_ref()
                .is_some_and(|cp| cp.num_code_groups != 16)
        {
            return Err(TtsError::ConfigError(
                "Qwen cloning requires exactly 16 codec groups".into(),
            ));
        }
        Ok(())
    }
}

fn lock_error(component: &str) -> TtsError {
    TtsError::ModelError(format!("Qwen {component} lock poisoned"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use candle_nn::VarBuilder;

    fn model() -> Result<Qwen3TtsModel, TtsError> {
        let config = Qwen3TtsConfig::from_bytes(
            br#"{"tts_model_type":"base","talker_config":{
            "hidden_size":4,"num_hidden_layers":0,"num_attention_heads":1,
            "num_key_value_heads":1,"head_dim":4,"intermediate_size":8,
            "vocab_size":8,"text_vocab_size":8,"text_hidden_size":4,"codec_eos_token_id":7,
            "max_position_embeddings":32,"codec_language_id":{"English":5},
            "code_predictor_config":{"hidden_size":4,"num_hidden_layers":0,
            "num_attention_heads":1,"num_key_value_heads":1,"head_dim":4,
            "intermediate_size":8,"vocab_size":8,"num_code_groups":16}}}"#,
        )?;
        let vb = VarBuilder::zeros(DType::F32, &Device::Cpu);
        let talker = TalkerLm::load(&config.talker_config, vb.clone(), &Device::Cpu, DType::F32)?;
        let cp_config = config.talker_config.code_predictor_config.as_ref().unwrap();
        let cp = CodePredictor::load(cp_config, 4, vb, &Device::Cpu, DType::F32)?;
        Ok(Qwen3TtsModel {
            config,
            device: Device::Cpu,
            dtype: DType::F32,
            files: ModelFiles::default(),
            talker: Mutex::new(talker),
            code_predictor: Some(Mutex::new(cp)),
            speech_tokenizer: None,
        })
    }

    #[test]
    fn clone_hook_hidden_shapes_and_normalized_language() -> Result<(), TtsError> {
        let model = model()?;
        assert_eq!(model.language_id("en"), Some(5));
        assert_eq!(model.language_id(" ENGLISH "), Some(5));
        assert_eq!(model.language_id("auto"), None);
        assert_eq!(model.language_id("unknown"), None);
        for tensor in [
            model.text_hidden(&[1, 2])?,
            model.codec_hidden(&[1, 2])?,
            model.code_group_hidden(1, &[1, 2])?,
            model.code_group_hidden(15, &[1, 2])?,
        ] {
            assert_eq!(tensor.dims(), [1, 2, 4]);
            assert_eq!(tensor.dtype(), DType::F32);
        }
        assert!(model.code_group_hidden(0, &[1]).is_err());
        assert!(model.code_group_hidden(16, &[1]).is_err());
        assert_eq!(model.special_ids().tts_bos, 151672);
        assert_eq!(model.special_ids().codec_bos, 2149);
        assert!(matches!(
            model.tokenize_template("unchanged"),
            Err(TtsError::FileMissing(_))
        ));
        Ok(())
    }

    #[test]
    fn clone_hook_generation_and_validation() -> Result<(), TtsError> {
        let mut model = model()?;
        let prompt = Tensor::zeros((1, 2, 4), DType::F32, &Device::Cpu)?;
        let pad = Tensor::zeros(4, DType::F32, &Device::Cpu)?;
        let options = CodeGenOptions {
            max_tokens: 3,
            temperature: 0.,
            sub_temperature: 0.,
            ..Default::default()
        };
        assert_eq!(
            model.generate_codes_from_prompt(&prompt, &prompt, &pad, &options)?,
            [[0; 16]; 3]
        );
        assert!(model
            .generate_codes_from_prompt(
                &prompt,
                &prompt,
                &pad,
                &CodeGenOptions {
                    max_tokens: 0,
                    ..options
                }
            )
            .is_err());
        assert!(model
            .generate_codes_from_prompt(&prompt, &prompt, &pad.unsqueeze(0)?, &options)
            .is_err());
        model.config.talker_config.num_code_groups = 8;
        assert!(matches!(
            model.generate_codes_from_prompt(&prompt, &prompt, &pad, &options),
            Err(TtsError::ConfigError(_))
        ));
        assert!(matches!(
            model.decode_codes(&[[0; 16]]),
            Err(TtsError::ConfigError(_))
        ));
        Ok(())
    }
}

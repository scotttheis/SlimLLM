//! Qwen clone prompts: embedding rows use `[1, sequence, hidden]` layout.

use any_tts::TtsError;
use any_tts::models::qwen3_tts::model::{CodeGenOptions, Qwen3TtsModel};
use candle_core::Tensor;

use crate::error::AudioError;

use super::{
    CloneMode, ClonePrompt, IclPrompt, codec_encoder::ClipCodeEncoder,
    speaker_encoder::SpeakerEncoder,
};

pub(super) struct PromptRows {
    pub(super) prefill: Tensor,
    pub(super) trailing: Tensor,
    pub(super) tts_pad: Tensor,
}

pub(super) fn make_clone_prompt(
    encoder: &SpeakerEncoder,
    clip_code_encoder: Option<&mut ClipCodeEncoder>,
    samples: &[f32],
    sample_rate: u32,
    mode: CloneMode,
    clip_name: &str,
    reference_text: Option<&str>,
) -> Result<ClonePrompt, AudioError> {
    let samples = if sample_rate == 24_000 {
        samples.to_vec()
    } else {
        slimllm_sound::resample::resample_mono(samples, sample_rate, 24_000)
            .map_err(|error| AudioError::Engine(format!("reference clip resampling: {error}")))?
    };
    let speaker = encoder.encode(&samples)?;
    let has_reference_text = reference_text.is_some_and(|text| !text.trim().is_empty());
    let codes = if mode != CloneMode::XVector && has_reference_text {
        let clip_code_encoder = clip_code_encoder.ok_or_else(|| {
            AudioError::Engine("ICL reference text was provided without a clip-code encoder".into())
        })?;
        Some(clip_code_encoder.encode(&samples)?)
    } else {
        None
    };
    finish_clone_prompt(speaker, mode, clip_name, reference_text, codes)
}

fn finish_clone_prompt(
    speaker: Vec<f32>,
    mode: CloneMode,
    clip_name: &str,
    reference_text: Option<&str>,
    codes: Option<Vec<[u32; 16]>>,
) -> Result<ClonePrompt, AudioError> {
    if mode == CloneMode::XVector {
        return Ok(ClonePrompt {
            speaker,
            icl: None,
            message: None,
        });
    }

    let Some(reference_text) = reference_text
        .map(str::trim)
        .filter(|text| !text.is_empty())
    else {
        return Ok(ClonePrompt {
            speaker,
            icl: None,
            message: (mode == CloneMode::Icl)
                .then(|| format!("no reference text for {clip_name}; using voice-only cloning")),
        });
    };
    let codes = codes.ok_or_else(|| {
        AudioError::Engine("ICL reference text was provided without encoded clip codes".into())
    })?;
    if codes.is_empty() {
        return Err(AudioError::Engine(
            "ICL reference audio produced no codec frames".into(),
        ));
    }

    Ok(ClonePrompt {
        speaker,
        icl: Some(super::IclPrompt {
            codes,
            ref_text: reference_text.to_owned(),
        }),
        message: None,
    })
}

pub(super) fn speak_cloned(
    model: &Qwen3TtsModel,
    prompt: &ClonePrompt,
    text: &str,
    language: &str,
    options: &CodeGenOptions,
) -> Result<Vec<f32>, AudioError> {
    if model.tts_model_type() != "base" {
        return Err(AudioError::Engine(format!(
            "Qwen3-TTS cloning requires a Base model, got '{}'",
            model.tts_model_type()
        )));
    }
    let (rows, clip_codes) = if let Some(icl) = prompt.icl.as_ref() {
        let rows = build_icl_prompt(model, &prompt.speaker, text, language, icl)
            .map_err(|error| AudioError::Engine(format!("Qwen3-TTS ICL prompt: {error}")))?;
        (rows, Some(icl.codes.as_slice()))
    } else {
        let rows = build_xvec_prompt(model, &prompt.speaker, text, language)
            .map_err(|error| AudioError::Engine(format!("Qwen3-TTS clone prompt: {error}")))?;
        (rows, None)
    };
    let generated_codes = model
        .generate_codes_from_prompt(&rows.prefill, &rows.trailing, &rows.tts_pad, options)
        .map_err(|error| AudioError::Engine(format!("Qwen3-TTS clone generation: {error}")))?;
    let Some(clip_codes) = clip_codes else {
        return model
            .decode_codes(&generated_codes)
            .map_err(|error| AudioError::Engine(format!("Qwen3-TTS clone decoding: {error}")));
    };
    if generated_codes.is_empty() {
        return Err(AudioError::Engine(
            "Qwen3-TTS ICL generation produced no codec frames".into(),
        ));
    }
    let clip_frames = clip_codes.len();
    let mut all_codes = Vec::with_capacity(clip_frames + generated_codes.len());
    all_codes.extend_from_slice(clip_codes);
    all_codes.extend_from_slice(&generated_codes);
    let total_frames = all_codes.len();
    let samples = model
        .decode_codes(&all_codes)
        .map_err(|error| AudioError::Engine(format!("Qwen3-TTS ICL decoding: {error}")))?;
    let clip_samples = clip_frames
        .checked_mul(samples.len())
        .ok_or_else(|| AudioError::Engine("ICL audio crop length overflow".into()))?
        / total_frames;
    if clip_samples > samples.len() {
        return Err(AudioError::Engine(
            "ICL audio crop exceeds decoded samples".into(),
        ));
    }
    Ok(samples.into_iter().skip(clip_samples).collect())
}

fn build_xvec_prompt(
    model: &Qwen3TtsModel,
    speaker: &[f32],
    text: &str,
    language: &str,
) -> Result<PromptRows, TtsError> {
    let base = build_prompt_base(model, speaker, text, language)?;
    let codec_len = base.codec_rows.dim(1)?;
    let pad_count = codec_len
        .checked_sub(2)
        .ok_or_else(|| TtsError::ModelError("Qwen codec prefix is incomplete".into()))?;
    let pad_rows = base.tts_pad_row.repeat(&[1, pad_count, 1])?;
    let codec_before_last = base.codec_rows.narrow(1, 0, codec_len - 1)?;
    let codec_prefix = Tensor::cat(&[&pad_rows, &base.tts_bos], 1)?.add(&codec_before_last)?;

    let first_word = model.text_hidden(&base.words[..1])?;
    let final_codec_row = base.codec_rows.narrow(1, codec_len - 1, 1)?;
    let first_text_row = first_word.add(&final_codec_row)?;
    let prefill = Tensor::cat(&[&base.role_hidden, &codec_prefix, &first_text_row], 1)?;
    let trailing = if base.words.len() > 1 {
        let remaining_words = model.text_hidden(&base.words[1..])?;
        Tensor::cat(&[&remaining_words, &base.tts_eos], 1)?
    } else {
        base.tts_eos
    };

    Ok(PromptRows {
        prefill,
        trailing,
        tts_pad: base.tts_pad,
    })
}

fn build_icl_prompt(
    model: &Qwen3TtsModel,
    speaker: &[f32],
    text: &str,
    language: &str,
    icl: &IclPrompt,
) -> Result<PromptRows, TtsError> {
    if icl.ref_text.trim().is_empty() || icl.codes.is_empty() {
        return Err(TtsError::ConfigError(
            "ICL prompt requires reference text and codec frames".into(),
        ));
    }
    let base = build_prompt_base(model, speaker, text, language)?;
    let codec_len = base.codec_rows.dim(1)?;
    let pad_count = codec_len
        .checked_sub(2)
        .ok_or_else(|| TtsError::ModelError("Qwen codec prefix is incomplete".into()))?;
    let pad_rows = base.tts_pad_row.repeat(&[1, pad_count, 1])?;
    let codec_before_last = base.codec_rows.narrow(1, 0, codec_len - 1)?;
    let codec_prefix = Tensor::cat(&[&pad_rows, &base.tts_bos], 1)?.add(&codec_before_last)?;
    let prefix = Tensor::cat(&[&base.role_hidden, &codec_prefix], 1)?;

    let reference_template = format!("<|im_start|>assistant\n{}<|im_end|>\n", icl.ref_text.trim());
    let reference_ids = model.tokenize_template(&reference_template)?;
    if reference_ids.len() < 5 {
        return Err(TtsError::ModelError(
            "Qwen3-TTS reference text is too short after tokenization".into(),
        ));
    }
    let reference_words = &reference_ids[3..reference_ids.len() - 2];
    let mut prompt_words = Vec::with_capacity(reference_words.len() + base.words.len());
    prompt_words.extend_from_slice(reference_words);
    prompt_words.extend_from_slice(&base.words);
    let text_rows = model.text_hidden(&prompt_words)?;
    let text_rows = Tensor::cat(&[&text_rows, &base.tts_eos], 1)?;
    let code_rows = build_icl_codec_rows(model, &icl.codes)?;
    let code_len = code_rows.dim(1)?;
    let text_len = text_rows.dim(1)?;

    let (aligned_text, trailing) = if text_len > code_len {
        (
            text_rows.narrow(1, 0, code_len)?,
            text_rows.narrow(1, code_len, text_len - code_len)?,
        )
    } else {
        let pad_rows = base.tts_pad_row.repeat(&[1, code_len - text_len, 1])?;
        (Tensor::cat(&[&text_rows, &pad_rows], 1)?, base.tts_pad_row)
    };
    let aligned_rows = aligned_text.add(&code_rows)?;
    let prefill = Tensor::cat(&[&prefix, &aligned_rows], 1)?;
    Ok(PromptRows {
        prefill,
        trailing,
        tts_pad: base.tts_pad,
    })
}

fn build_icl_codec_rows(model: &Qwen3TtsModel, codes: &[[u32; 16]]) -> Result<Tensor, TtsError> {
    let special = model.special_ids();
    let group_zero = codes.iter().map(|frame| frame[0]).collect::<Vec<_>>();
    let mut frame_rows = model.codec_hidden(&group_zero)?;
    for group in 1..16 {
        let ids = codes.iter().map(|frame| frame[group]).collect::<Vec<_>>();
        let hidden = model.code_group_hidden(group, &ids)?;
        frame_rows = frame_rows.add(&hidden)?;
    }
    let codec_bos = model.codec_hidden(&[special.codec_bos])?;
    Ok(Tensor::cat(&[&codec_bos, &frame_rows], 1)?)
}

struct PromptBase {
    words: Vec<u32>,
    role_hidden: Tensor,
    codec_rows: Tensor,
    tts_bos: Tensor,
    tts_eos: Tensor,
    tts_pad_row: Tensor,
    tts_pad: Tensor,
}

fn build_prompt_base(
    model: &Qwen3TtsModel,
    speaker: &[f32],
    text: &str,
    language: &str,
) -> Result<PromptBase, TtsError> {
    let hidden = model.hidden_size();
    if speaker.len() != hidden {
        return Err(TtsError::ConfigError(format!(
            "speaker vector has {} values; Qwen3-TTS hidden size is {hidden}",
            speaker.len()
        )));
    }
    let template = format!("<|im_start|>assistant\n{text}<|im_end|>\n<|im_start|>assistant\n");
    let token_ids = model.tokenize_template(&template)?;
    if token_ids.len() < 8 {
        return Err(TtsError::ModelError(
            "Qwen3-TTS text is too short after tokenization".into(),
        ));
    }
    let words = token_ids[3..token_ids.len() - 5].to_vec();
    if words.is_empty() {
        return Err(TtsError::ModelError(
            "Qwen3-TTS text must contain at least one token".into(),
        ));
    }

    let special = model.special_ids();
    let text_specials = model.text_hidden(&[special.tts_bos, special.tts_eos, special.tts_pad])?;
    let tts_bos = text_specials.narrow(1, 0, 1)?;
    let tts_eos = text_specials.narrow(1, 1, 1)?;
    let tts_pad_row = text_specials.narrow(1, 2, 1)?;
    let tts_pad = tts_pad_row.reshape((hidden,))?;
    let language_ids = if language.trim().eq_ignore_ascii_case("auto") {
        vec![
            special.codec_nothink,
            special.codec_think_bos,
            special.codec_think_eos,
        ]
    } else {
        let language_id = model
            .language_id(language)
            .ok_or_else(|| TtsError::UnsupportedLanguage(language.to_owned()))?;
        vec![
            special.codec_think,
            special.codec_think_bos,
            language_id,
            special.codec_think_eos,
        ]
    };
    let language_hidden = model.codec_hidden(&language_ids)?;
    let speaker_hidden = Tensor::from_vec(speaker.to_vec(), (1, 1, hidden), model.device())?
        .to_dtype(model.compute_dtype())?;
    let codec_suffix = model.codec_hidden(&[special.codec_pad, special.codec_bos])?;
    let codec_rows = Tensor::cat(&[&language_hidden, &speaker_hidden, &codec_suffix], 1)?;
    let role_hidden = model.text_hidden(&token_ids[..3])?;

    Ok(PromptBase {
        words,
        role_hidden,
        codec_rows,
        tts_bos,
        tts_eos,
        tts_pad_row,
        tts_pad,
    })
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "icl_prompt_tests.rs"]
mod icl_tests;

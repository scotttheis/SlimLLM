//! IndexTTS-2 English text normalization, SentencePiece encoding, and segmentation.

mod normalize;
mod number_text;
mod number_words;
mod numbers;
mod spm;
mod units;

use std::path::Path;

use crate::{AudioError, Result};

const MAX_TEXT_TOKENS: usize = 120;

/// IndexTTS-2's text normalizer and SentencePiece unigram tokenizer.
pub struct TextFrontend {
    tokenizer: spm::SentencePieceTokenizer,
}

/// The complete text encoding passed to the IndexTTS-2 GPT, partitioned into segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedText {
    /// English-normalized input before upper-casing and SentencePiece normalization.
    pub normalized: String,
    /// SentencePiece pieces for the entire normalized line.
    pub tokens: Vec<String>,
    /// SentencePiece vocabulary ids aligned with `tokens`.
    pub ids: Vec<u32>,
    /// Segments produced by IndexTTS-2's 120-piece splitting rule.
    pub segments: Vec<TextSegment>,
}

/// One GPT text segment, with SentencePiece pieces and their vocabulary ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSegment {
    /// SentencePiece pieces in this segment.
    pub tokens: Vec<String>,
    /// SentencePiece vocabulary ids aligned with `tokens`.
    pub ids: Vec<u32>,
}

impl TextFrontend {
    /// Loads a SentencePiece unigram model from the IndexTTS-2 `bpe.model` path.
    pub fn from_model_file(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            tokenizer: spm::SentencePieceTokenizer::from_file(path)?,
        })
    }

    /// Normalizes, tokenizes, and splits a line using the IndexTTS-2 text front end.
    pub fn encode(&self, input: &str) -> Result<EncodedText> {
        let normalized = normalize::english_normalize(input);
        let encoded = self.tokenizer.encode(input, &normalized)?;
        let token_groups = normalize::split_segments(&encoded.tokens, MAX_TEXT_TOKENS);
        let mut piece_ids = std::collections::HashMap::new();
        for (token, id) in encoded.tokens.iter().zip(&encoded.ids) {
            piece_ids.entry(token.clone()).or_insert(*id);
        }
        let mut segments = Vec::with_capacity(token_groups.len());
        for tokens in token_groups {
            let ids = tokens
                .iter()
                .map(|token| {
                    piece_ids.get(token).copied().ok_or_else(|| {
                        AudioError::Engine(format!(
                            "IndexTTS-2 segment contains unknown SentencePiece {token:?}"
                        ))
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            segments.push(TextSegment { tokens, ids });
        }
        Ok(EncodedText {
            normalized,
            tokens: encoded.tokens,
            ids: encoded.ids,
            segments,
        })
    }
}

/// Applies the English normalization used before IndexTTS-2 tokenization.
pub fn normalize_text(input: &str) -> String {
    normalize::english_normalize(input)
}

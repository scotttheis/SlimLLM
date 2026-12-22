//! Reader for the small SentencePiece model protobuf and its unigram tokenizer adapter.

use std::path::Path;

use tokenizers::Tokenizer;
use tokenizers::models::unigram::Unigram;
use tokenizers::normalizers::replace::ReplacePattern;
use tokenizers::normalizers::{Precompiled, Replace, Sequence};
use tokenizers::pre_tokenizers::metaspace::{Metaspace, PrependScheme};

use crate::{AudioError, Result};

/// A loaded SentencePiece unigram model backed by its precompiled normalizer map.
pub(super) struct SentencePieceTokenizer {
    tokenizer: Tokenizer,
}

/// SentencePiece pieces and ids returned for one prepared line.
pub(super) struct SpmEncoding {
    pub(super) tokens: Vec<String>,
    pub(super) ids: Vec<u32>,
}

#[derive(Debug)]
struct SentencePieceModel {
    vocab: Vec<(String, f64)>,
    unk_id: usize,
    precompiled_charsmap: Vec<u8>,
}

impl SentencePieceTokenizer {
    /// Reads a SentencePiece `.model` file and builds the unigram tokenizer used by IndexTTS-2.
    pub(super) fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        let model = parse_model(&bytes)?;
        let unigram = Unigram::from(model.vocab, Some(model.unk_id), false).map_err(|error| {
            AudioError::Engine(format!("invalid IndexTTS-2 unigram vocabulary: {error}"))
        })?;
        let precompiled = Precompiled::from(&model.precompiled_charsmap).map_err(|error| {
            AudioError::Engine(format!(
                "invalid SentencePiece precompiled charsmap: {error}"
            ))
        })?;
        let whitespace =
            Replace::new(ReplacePattern::Regex(r"\s+".to_owned()), " ").map_err(|error| {
                AudioError::Engine(format!("invalid SentencePiece whitespace rule: {error}"))
            })?;
        let normalizer = Sequence::new(vec![precompiled.into(), whitespace.into()]);
        let mut tokenizer = Tokenizer::new(unigram);
        tokenizer.with_normalizer(Some(normalizer));
        tokenizer.with_pre_tokenizer(Some(Metaspace::new('▁', PrependScheme::Always, false)));
        Ok(Self { tokenizer })
    }

    /// Applies the front.py CJK split and uppercase rules before SentencePiece normalization.
    pub(super) fn encode(&self, input: &str, normalized: &str) -> Result<SpmEncoding> {
        if normalized.is_empty() {
            return Ok(SpmEncoding {
                tokens: Vec::new(),
                ids: Vec::new(),
            });
        }
        let prepared = if input.trim().chars().count() == 1 {
            input.to_owned()
        } else {
            tokenize_by_cjk_char(normalized)
        };
        let encoded = self.tokenizer.encode(prepared, false).map_err(|error| {
            AudioError::Engine(format!("SentencePiece encoding failed: {error}"))
        })?;
        Ok(SpmEncoding {
            tokens: encoded.get_tokens().to_vec(),
            ids: encoded.get_ids().to_vec(),
        })
    }
}

fn tokenize_by_cjk_char(input: &str) -> String {
    let mut parts = Vec::new();
    let mut non_cjk = String::new();
    for character in input.trim().chars() {
        if is_cjk(character) {
            let stripped = non_cjk.trim();
            if !stripped.is_empty() {
                parts.push(stripped.to_uppercase());
            }
            non_cjk.clear();
            parts.push(character.to_uppercase().to_string());
        } else {
            non_cjk.push(character);
        }
    }
    let stripped = non_cjk.trim();
    if !stripped.is_empty() {
        parts.push(stripped.to_uppercase());
    }
    parts.join(" ")
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32,
        0x1100..=0x11ff
        | 0x2e80..=0xa4cf
        | 0xa840..=0xd7af
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f
        | 0xff65..=0xffdc
        | 0x20000..=0x2ffff)
}

fn parse_model(bytes: &[u8]) -> Result<SentencePieceModel> {
    let mut model = ProtobufReader::new(bytes);
    let mut vocab = Vec::new();
    let mut precompiled_charsmap = None;
    while let Some(field) = model.next_field()? {
        match (field.number, field.value) {
            (1, FieldValue::Bytes(piece)) => vocab.push(parse_piece(piece)?),
            (3, FieldValue::Bytes(spec)) => {
                if let Some(charsmap) = parse_normalizer_spec(spec)? {
                    precompiled_charsmap = Some(charsmap);
                }
            }
            _ => {}
        }
    }
    let unk_id = vocab
        .iter()
        .position(|(piece, _)| piece == "<unk>")
        .ok_or_else(|| model_error("vocabulary does not contain <unk>"))?;
    let precompiled_charsmap = precompiled_charsmap
        .ok_or_else(|| model_error("normalizer spec has no precompiled charsmap"))?;
    Ok(SentencePieceModel {
        vocab,
        unk_id,
        precompiled_charsmap,
    })
}

fn parse_piece(bytes: &[u8]) -> Result<(String, f64)> {
    let mut reader = ProtobufReader::new(bytes);
    let mut piece = None;
    let mut score = None;
    while let Some(field) = reader.next_field()? {
        match (field.number, field.value) {
            (1, FieldValue::Bytes(value)) => {
                piece = Some(
                    std::str::from_utf8(value)
                        .map_err(|_| model_error("piece text is not valid UTF-8"))?
                        .to_owned(),
                );
            }
            (2, FieldValue::Fixed32(value)) => {
                let bytes: [u8; 4] = value
                    .try_into()
                    .map_err(|_| model_error("piece score is not a 32-bit float"))?;
                score = Some(f32::from_le_bytes(bytes) as f64);
            }
            (3, FieldValue::Varint(_piece_type)) => {}
            _ => {}
        }
    }
    Ok((
        piece.ok_or_else(|| model_error("piece has no text"))?,
        score.ok_or_else(|| model_error("piece has no score"))?,
    ))
}

fn parse_normalizer_spec(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut reader = ProtobufReader::new(bytes);
    let mut charsmap = None;
    while let Some(field) = reader.next_field()? {
        if field.number == 2
            && let FieldValue::Bytes(value) = field.value
        {
            charsmap = Some(value.to_vec());
        }
    }
    Ok(charsmap)
}

#[derive(Clone, Copy)]
struct Field<'a> {
    number: u64,
    value: FieldValue<'a>,
}

#[derive(Clone, Copy)]
enum FieldValue<'a> {
    Varint(u64),
    Fixed32(&'a [u8]),
    Fixed64,
    Bytes(&'a [u8]),
}

struct ProtobufReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> ProtobufReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    fn next_field(&mut self) -> Result<Option<Field<'a>>> {
        if self.cursor == self.bytes.len() {
            return Ok(None);
        }
        let tag = self.read_varint()?;
        let number = tag >> 3;
        let wire = (tag & 0x07) as u8;
        if number == 0 {
            return Err(model_error("protobuf field number is zero"));
        }
        let value = match wire {
            0 => FieldValue::Varint(self.read_varint()?),
            1 => {
                self.read_bytes(8)?;
                FieldValue::Fixed64
            }
            2 => {
                let length = usize::try_from(self.read_varint()?)
                    .map_err(|_| model_error("protobuf field length is too large"))?;
                FieldValue::Bytes(self.read_bytes(length)?)
            }
            5 => FieldValue::Fixed32(self.read_bytes(4)?),
            _ => return Err(model_error("protobuf field has an unsupported wire type")),
        };
        Ok(Some(Field { number, value }))
    }

    fn read_varint(&mut self) -> Result<u64> {
        let mut value = 0_u64;
        for index in 0..10 {
            let byte = *self
                .bytes
                .get(self.cursor)
                .ok_or_else(|| model_error("truncated protobuf varint"))?;
            self.cursor += 1;
            if index == 9 && byte > 1 {
                return Err(model_error("protobuf varint overflows 64 bits"));
            }
            value |= u64::from(byte & 0x7f) << (index * 7);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(model_error("protobuf varint is longer than 10 bytes"))
    }

    fn read_bytes(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .cursor
            .checked_add(length)
            .ok_or_else(|| model_error("protobuf field length overflows"))?;
        let value = self
            .bytes
            .get(self.cursor..end)
            .ok_or_else(|| model_error("truncated protobuf field"))?;
        self.cursor = end;
        Ok(value)
    }
}

fn model_error(message: &str) -> AudioError {
    AudioError::Engine(format!("IndexTTS-2 SentencePiece model: {message}"))
}

#[cfg(test)]
mod tests {
    use super::parse_model;

    #[test]
    fn protobuf_reader_extracts_unigram_pieces_and_precompiled_charsmap() {
        let model_bytes = [
            0x0a, 0x0e, // model.pieces: message length 14
            0x0a, 0x05, b'<', b'u', b'n', b'k', b'>', // piece: "<unk>"
            0x15, 0x00, 0x00, 0xa0, 0xbf, // score: -1.25f32
            0x18, 0x02, // piece type: UNKNOWN
            0x0a, 0x0a, // model.pieces: message length 10
            0x0a, 0x01, b'a', // piece: "a"
            0x15, 0x00, 0x00, 0x00, 0xc0, // score: -2.0f32
            0x18, 0x01, // piece type: NORMAL
            0x1a, 0x04, // model.normalizer_spec: message length 4
            0x12, 0x02, 0xaa, 0xbb, // precompiled_charsmap
        ];

        let parsed = parse_model(&model_bytes).expect("the hand-made model is valid");

        assert_eq!(
            parsed.vocab,
            vec![("<unk>".to_owned(), -1.25), ("a".to_owned(), -2.0)]
        );
        assert_eq!(parsed.unk_id, 0);
        assert_eq!(parsed.precompiled_charsmap, [0xaa, 0xbb]);
    }

    #[test]
    fn protobuf_reader_rejects_a_truncated_normalizer_field() {
        let error = parse_model(&[0x1a, 0x08, 0x12, 0x03, 0xaa])
            .expect_err("a length beyond the input must be rejected");

        assert!(error.to_string().contains("truncated"));
    }
}

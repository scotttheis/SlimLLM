#![cfg(feature = "candle")]

use std::path::PathBuf;

use serde::Deserialize;
use slimllm_audio::engines::indextts::text::TextFrontend;

#[derive(Deserialize)]
struct GoldenText {
    input: String,
    normalized: String,
    tokens: Vec<String>,
    ids: Vec<u32>,
    segments: Vec<Vec<String>>,
    #[serde(default)]
    fixed_from_official: bool,
}

#[test]
fn text_matches_official() {
    let fixture: Vec<GoldenText> =
        serde_json::from_str(include_str!("fixtures/indextts/text_golden.json"))
            .expect("the IndexTTS-2 text fixture is valid JSON");

    let model_dir = std::env::var_os("SLIMLLM_INDEXTTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\SlimLLM-test\indextts-spike\model"));
    let model_file = model_dir.join("bpe.model");
    if !model_file.is_file() {
        println!(
            "SKIP text_matches_official: SentencePiece model not found at {}; set SLIMLLM_INDEXTTS_DIR to the IndexTTS-2 model folder",
            model_file.display()
        );
        return;
    }

    let frontend = TextFrontend::from_model_file(&model_file)
        .expect("load IndexTTS-2 SentencePiece model from SLIMLLM_INDEXTTS_DIR");
    let mut mismatches = Vec::new();
    for (index, expected) in fixture.iter().enumerate() {
        match frontend.encode(&expected.input) {
            Ok(actual) => {
                let actual_segments: Vec<Vec<String>> = actual
                    .segments
                    .iter()
                    .map(|segment| segment.tokens.clone())
                    .collect();
                let mut differences = Vec::new();
                if actual.normalized != expected.normalized {
                    differences.push(format!(
                        "normalized: expected {:?}, got {:?}",
                        expected.normalized, actual.normalized
                    ));
                }
                if actual.tokens != expected.tokens {
                    differences.push(format!(
                        "tokens: expected {:?}, got {:?}",
                        expected.tokens, actual.tokens
                    ));
                }
                if actual.ids != expected.ids {
                    differences.push(format!(
                        "ids: expected {:?}, got {:?}",
                        expected.ids, actual.ids
                    ));
                }
                if actual_segments != expected.segments {
                    differences.push(format!(
                        "segments: expected {:?}, got {:?}",
                        expected.segments, actual_segments
                    ));
                }
                if !differences.is_empty() {
                    mismatches.push(format!(
                        "fixture entry {index}{}: {:?}\n  {}",
                        if expected.fixed_from_official {
                            " (fixed_from_official)"
                        } else {
                            ""
                        },
                        expected.input,
                        differences.join("\n  ")
                    ));
                }
            }
            Err(error) => mismatches.push(format!(
                "fixture entry {index}{}: {:?}\n  encoding failed: {error}",
                if expected.fixed_from_official {
                    " (fixed_from_official)"
                } else {
                    ""
                },
                expected.input
            )),
        }
    }

    assert!(
        mismatches.is_empty(),
        "IndexTTS-2 text front-end mismatches:\n{}",
        mismatches.join("\n\n")
    );
}

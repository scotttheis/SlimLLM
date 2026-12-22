use crate::engines::qwen_clone::CloneMode;
use crate::error::AudioError;

use super::finish_clone_prompt;

#[test]
fn icl_without_transcript_falls_back() -> Result<(), AudioError> {
    let speaker = vec![0.25, -0.5];
    let prompt = finish_clone_prompt(speaker.clone(), CloneMode::Icl, "Man01", None, None)?;

    assert_eq!(prompt.speaker, speaker);
    assert!(prompt.icl.is_none());
    assert_eq!(
        prompt.message.as_deref(),
        Some("no reference text for Man01; using voice-only cloning")
    );
    Ok(())
}

#[test]
fn auto_without_transcript_uses_voice_only_without_a_message() -> Result<(), AudioError> {
    let prompt = finish_clone_prompt(vec![0.25], CloneMode::Auto, "Man01", None, None)?;

    assert!(prompt.icl.is_none());
    assert!(prompt.message.is_none());
    Ok(())
}

#[test]
fn auto_with_transcript_builds_an_icl_payload() -> Result<(), AudioError> {
    let codes = vec![[7_u32; 16]];
    let prompt = finish_clone_prompt(
        vec![0.25],
        CloneMode::Auto,
        "Man01",
        Some("  hello there  "),
        Some(codes.clone()),
    )?;

    let icl = prompt.icl.ok_or_else(|| {
        AudioError::Engine("Auto mode with a transcript did not select ICL".into())
    })?;
    assert_eq!(icl.ref_text, "hello there");
    assert_eq!(icl.codes, codes);
    assert!(prompt.message.is_none());
    Ok(())
}

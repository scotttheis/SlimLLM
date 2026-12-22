//! Task 14.2 part (d): every Voice tool, table-driven from `tests/eval/cases.rs`, with fake
//! speaking/listening models, a fake microphone and fake speakers (`eval/server.rs`).
#![cfg(feature = "voice")]

mod eval;

use std::path::Path;

use serde_json::json;

use eval::calls::{call, everything, example, part, still_answers};
use eval::cases::Area;
use eval::server::start_with;

/// A one-tone 24 kHz mono WAV file.
fn write_clip(path: &Path, seconds: f32) {
    let rate = 24_000u32;
    let samples: Vec<f32> = (0..(seconds * rate as f32) as usize)
        .map(|n| 0.3 * (n as f32 * 0.05).sin())
        .collect();
    slimllm_voice::sound::wav::write_wav(path, rate, &samples).unwrap();
}

#[tokio::test]
async fn part_d_voice_tools_answer_correctly() {
    let server = start_with(everything(false)).await;
    let tmp = server._tmp.path().to_path_buf();
    write_clip(&tmp.join("clip.wav"), 1.0);
    std::fs::create_dir_all(tmp.join("clips")).unwrap();
    write_clip(&tmp.join("clips").join("Narrator.wav"), 4.0);

    let mut problems = Vec::new();
    for case in part(Area::Voice) {
        let reply = call(&server, case.tool, example(&case, &server)).await;
        let text = reply.text();
        let short: String = text.chars().take(300).collect();
        if reply.failed() {
            problems.push(format!("{}: failed: {short}", case.tool));
        }
        for want in case.expect {
            if !text.contains(want) {
                problems.push(format!("{}: no {want:?} in: {short}", case.tool));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    // Effects: the spoken file exists, and the prepared voice is listed.
    assert!(
        tmp.join("say.wav").metadata().unwrap().len() > 44,
        "say.wav is empty"
    );
    let listed = call(&server, "voice_list", json!({})).await.text();
    assert!(
        listed.contains("eval"),
        "the prepared voice is not listed: {listed}"
    );
    still_answers(&server).await;
}

/// Nothing found and refused input: readable errors that name the problem.
#[tokio::test]
async fn part_d_nothing_found_is_reported() {
    let server = start_with(everything(false)).await;
    let tmp = server._tmp.path().display().to_string().replace('\\', "/");
    write_clip(&server._tmp.path().join("short.wav"), 1.0);
    let cases = [
        (
            "voice_say",
            json!({"text": "Hi.", "voice": "nobody"}),
            "nobody",
        ),
        (
            "voice_transcribe",
            json!({"path": format!("{tmp}/missing.wav")}),
            "missing.wav",
        ),
        (
            "voice_prepare",
            json!({"paths": [format!("{tmp}/no-clips")], "name": "x"}),
            "no-clips",
        ),
        (
            "voice_prepare",
            json!({"paths": [format!("{tmp}/short.wav")], "name": "x"}),
            "short",
        ),
        (
            "voice_say",
            json!({"text": "Hi.", "output": "bare.wav"}),
            "full",
        ),
    ];
    let mut problems = Vec::new();
    for (tool, args, name) in cases {
        let reply = call(&server, tool, args).await;
        if !(reply.failed() && reply.text().contains(name)) {
            problems.push(format!("{tool} ({name}): {}", reply.text()));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    still_answers(&server).await;
}

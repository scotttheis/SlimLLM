//! Task 14.4 (the project plan Phase 14): the real run on this PC. Not part of `check.sh`: it needs the
//! installed program, a real engine with real models, the Internet, and downloads a speech
//! model. Run it by hand as docs/MCP_EVAL.md ("14.4 real run") says:
//!
//! `cargo test -p slimllm-mcp --test eval_real -- --ignored --nocapture`
//!
//! Every tool of the case table gets a row: PASS, FAIL, or SKIPPED with the reason.
//! Audio and Voice run on the CPU; only the chat model uses the GPU, after the gaming check.

mod eval;

use std::time::Duration;

use serde_json::{Value, json};

use eval::real::{Outcome, Real, link_tree};

const MIN: Duration = Duration::from_secs(60);

#[tokio::test]
#[ignore = "14.4: needs the installed program, real models, the Internet; run by hand"]
async fn real_run_on_this_pc() {
    let mut r = Real::start().await;
    engine_start(&mut r).await;
    chats(&mut r).await;
    voice(&mut r).await;
    audio_models(&mut r).await;
    audio_books(&mut r).await;
    extras(&mut r).await;
    engine_end(&mut r).await;
    let table = r.report();
    println!("\n{table}");
    let failed: Vec<String> = r.failures().iter().map(|f| f.tool.clone()).collect();
    assert!(failed.is_empty(), "failed: {failed:?}");
}

fn tmp(r: &Real, name: &str) -> String {
    r.root.join(name).display().to_string().replace('\\', "/")
}

async fn engine_start(r: &mut Real) {
    r.check_for("engine_status", json!({}), &["\"running\":false"])
        .await;
    r.check_example("start_engine", &[]).await;
    let (chat, embed) = (r.chat_model.clone(), r.embed_model.clone());
    r.check_for("list_models", json!({}), &["models", &chat, &embed])
        .await;
    r.check_example("list_profiles", &[]).await;
    let favorite = json!({"list": "chat", "id": chat.clone()});
    r.check_for("favorite_model", favorite, &[&chat]).await;
    if let Some(busy) = r.gpu_busy() {
        for tool in ["load_model", "chat", "benchmark"] {
            r.skip(tool, &busy);
        }
        return;
    }
    r.check_example("load_model", &[]).await;
    // The model file plus room for its context.
    let size = std::fs::metadata(r.root.join("models").join(format!("{chat}.gguf")))
        .map_or(0, |m| m.len() / (1024 * 1024));
    r.gpu_ours = u32::try_from(size).unwrap_or(0) + 2048;
    r.check_example("chat", &[]).await;
    r.check_example("benchmark", &[]).await;
}

async fn chats(r: &mut Real) {
    r.check_example("create_saved_chat", &[]).await;
    let seed = json!({"chat": {"format_version": 1, "title": "Seed", "messages": [
        {"role": "user", "content": "Name one colour.", "time": "2026-12-01T10:00:00Z"},
        {"role": "assistant", "content": "Blue.", "time": "2026-12-01T10:00:01Z"}
    ]}});
    let id = r.check("save_saved_chat", seed).await.data()["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let fill = [("{chat_id}", id.as_str())];
    r.check_example("list_saved_chats", &[]).await;
    r.check_example("get_saved_chat", &fill).await;
    let busy = r.gpu_busy();
    for tool in ["send_saved_chat", "redo_saved_chat", "continue_saved_chat"] {
        match &busy {
            Some(reason) => r.skip(tool, reason),
            None => {
                r.check_example(tool, &fill).await;
            }
        }
    }
    for tool in [
        "edit_saved_chat_message",
        "remove_saved_chat_turn",
        "rename_saved_chat",
        "delete_saved_chat",
        "list_system_prompts",
        "save_system_prompt",
        "delete_system_prompt",
        "list_api_keys",
        "create_api_key",
        "revoke_api_key",
        "spell_check",
        "add_spelling_word",
        "recent_errors",
    ] {
        r.check_example(tool, &fill).await;
    }
}

/// Speech for the listening, cloning and narrator steps comes from Voice itself.
const SPEECH: &str = "The quick brown fox jumps over the lazy dog. This clear and steady voice \
    reads a few sentences, so that there is enough speech to learn a narrator from it.";

async fn voice(r: &mut Real) {
    r.check_example("voice_list", &[]).await;
    r.check_example("voice_devices", &[]).await;
    r.check_example("voice_say", &[]).await;
    std::fs::create_dir_all(r.root.join("clips")).unwrap();
    let speech = tmp(r, "clips/speech.wav");
    r.check_for(
        "voice_say",
        json!({"text": SPEECH, "output": speech}),
        &["speech.wav"],
    )
    .await;
    r.check_for(
        "voice_transcribe",
        json!({"path": speech}),
        &["text", "fox"],
    )
    .await;
    r.check_example("voice_prepare", &[]).await;
    r.check_for("voice_list", json!({}), &["eval"]).await;
    let reason = r.case("voice_record").not_real.unwrap();
    r.skip("voice_record", reason);
}

async fn wait_download(r: &Real) -> Value {
    r.wait("audio_download_status", 20 * MIN, |s| {
        s["running"].is_null()
    })
    .await
    .1
}

fn idle(s: &Value) -> bool {
    s["generation"]["active"] != true
        && s["say"]["running"] != true
        && s["playback"]["active"] != true
        && s["export"].is_null()
}

async fn audio_idle(r: &Real, limit: Duration) -> (bool, Value) {
    r.wait("audio_status", limit, idle).await
}

async fn audio_models(r: &mut Real) {
    // No speech model yet: doctor must say so (and how to fix it); after the download it passes.
    r.check_refused(
        "doctor",
        json!({}),
        "Kokoro 82M': not installed",
        "before the Kokoro download it reported the missing model",
    )
    .await;
    r.check_example("audio_model_catalog", &[]).await;
    r.check_example("audio_download_status", &[]).await;
    // Download, stop at once, then download again: it continues from the kept part.
    r.check_for(
        "audio_download_model",
        json!({"id": "kokoro-82m"}),
        &["download"],
    )
    .await;
    r.check_example("audio_cancel_download", &[]).await;
    let stopped = wait_download(r).await;
    r.record(
        "audio_download_status",
        Outcome::Pass,
        format!("after cancel: {stopped}"),
    );
    r.check_for(
        "audio_download_model",
        json!({"id": "kokoro-82m"}),
        &["download"],
    )
    .await;
    let done = wait_download(r).await;
    let ok = done.to_string().to_lowercase().contains("kokoro")
        && !done.to_string().to_lowercase().contains("fail");
    r.record(
        "audio_download_model",
        if ok { Outcome::Pass } else { Outcome::Fail },
        format!("finished: {done}"),
    );
    r.check_for("audio_list_models", json!({}), &["kokoro-82m"])
        .await;
    r.check_for("doctor", json!({}), &["All checks passed"])
        .await;

    // Token: planted now (a token could have changed the public download), then forgotten.
    let token = r.root.join("data/hf_token.txt");
    std::fs::write(&token, eval::server::SECRETS[1]).unwrap();
    r.check_example("audio_forget_token", &[]).await;
    if token.exists() {
        r.record(
            "audio_forget_token",
            Outcome::Fail,
            "token file still there".into(),
        );
    }

    // Own model folder: registered, then removed (the folder stays).
    let own = r.root.join("own-model");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("config.json"), r#"{"model_type":"vibevoice"}"#).unwrap();
    std::fs::write(own.join("model.safetensors"), b"x").unwrap();
    std::fs::write(own.join("tokenizer.json"), b"{}").unwrap();
    let own_id = r.check_example("audio_add_own_model", &[]).await.data()["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    r.check_for(
        "audio_rename_model",
        json!({"id": own_id, "name": "Reader"}),
        &["Renamed"],
    )
    .await;
    r.check_example("audio_remove_own_model", &[("{own_model_id}", &own_id)])
        .await;

    // The user's other installed speech models, as hard links (cloning and prompt narrators).
    let user = slimllm_core::config::Config::load(None).unwrap();
    let user_models = user.audio.models_dir.clone().expect("[audio] models_dir");
    for name in ["VibeVoice-1.5B", "Qwen3-TTS-1.7B-CustomVoice"] {
        link_tree(
            &user_models.join(name),
            &r.root.join("audio-models").join(name),
        );
    }
    let prompt_src = std::fs::read_dir(user_models.join("voices/qwen3-prompts"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "pt"))
        .expect("a Qwen3 voice prompt");
    std::fs::copy(&prompt_src, r.root.join("prompt.pt")).unwrap();
    r.check_for(
        "audio_convert_models",
        json!({"path": tmp(r, "prompt.pt")}),
        &["converted"],
    )
    .await;
    audio_idle(r, 5 * MIN).await;
    r.check_example("audio_list_models", &[]).await;
}

/// The converted voice prompt, wherever the conversion put it.
fn find_prompt(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_prompt(&path) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == "prompt.safetensors") {
            return Some(path);
        }
    }
    None
}

async fn audio_books(r: &mut Real) {
    let speech = tmp(r, "clips/speech.wav");
    let prompt = find_prompt(&r.root.join("audio-models/converted"))
        .map(|p| p.display().to_string().replace('\\', "/"))
        .unwrap_or_default();
    r.check_example("audio_list_narrators", &[]).await;
    r.check(
        "audio_add_preset_narrator",
        json!({"name": "Reader", "model": "kokoro-82m", "voice": "af_heart"}),
    )
    .await;
    r.check(
        "audio_add_clip_narrator",
        json!({"name": "Clip", "model": "vibevoice-1.5b", "path": speech}),
    )
    .await;
    r.check(
        "audio_add_prompt_narrator",
        json!({"name": "Prompt", "model": "qwen3-tts-1.7b-customvoice", "path": prompt}),
    )
    .await;
    r.check_example("audio_update_narrator", &[]).await;

    r.check_example("audio_list_books", &[]).await;
    for tool in [
        "audio_create_book",
        "audio_set_narrator",
        "audio_set_pauses",
    ] {
        r.check_example(tool, &[]).await;
    }
    let line_id = r.check_example("audio_get_book", &[]).await.data()["lines"][0]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let fill = [("{line_id}", line_id.as_str())];
    r.check_example("audio_edit_line_text", &fill).await;
    r.check_example("audio_save_book", &[]).await;
    std::fs::write(r.root.join("book.txt"), "First line.\n\nSecond line.\n").unwrap();
    r.check_example("audio_import_file", &[]).await;
    r.check_example("audio_open_book", &[]).await;
    r.check_example("audio_regenerate_line", &fill).await;
    let (_, s) = audio_idle(r, 5 * MIN).await;
    let ok = s["book"]["done"] == 1;
    r.record(
        "audio_regenerate_line",
        if ok { Outcome::Pass } else { Outcome::Fail },
        format!("after: done = {}", s["book"]["done"]),
    );

    // Generation with pause and continue on a longer book (Kokoro on the CPU).
    let text: Vec<String> = (1..=12)
        .map(|n| format!("This is line {n} of the real evaluation book, read by Kokoro."))
        .collect();
    r.raw(
        "audio_create_book",
        json!({"name": "Long", "text": text.join("\n\n"), "narrator": "Reader"}),
    )
    .await;
    r.check_example("audio_generate", &[]).await;
    r.check_example("audio_pause", &[]).await;
    let (paused, _) = r
        .wait("audio_status", MIN, |s| {
            s["generation"]["state"] == "paused"
        })
        .await;
    if !paused {
        r.record("audio_pause", Outcome::Fail, "never reached paused".into());
    }
    r.check_example("audio_continue", &[]).await;
    let (_, s) = audio_idle(r, 15 * MIN).await;
    let ok = s["book"]["done"] == 12;
    r.record(
        "audio_generate",
        if ok { Outcome::Pass } else { Outcome::Fail },
        format!("12-line book: done = {}", s["book"]["done"]),
    );

    // Sound out loud is not played (the case table); the controls must refuse cleanly.
    for tool in ["audio_play", "audio_live_stream"] {
        let reason = r.case(tool).not_real.unwrap();
        r.skip(tool, reason);
    }
    for (tool, why) in [
        ("audio_playback_pause", "not active"),
        ("audio_playback_resume", "not paused"),
        ("audio_playback_stop", ""),
    ] {
        let reply = r.raw(tool, json!({})).await;
        let clean = why.is_empty() || (reply.failed() && reply.text().contains(why));
        let outcome = if clean {
            Outcome::Skipped(format!(
                "needs playback, and audio_play plays sound out loud (not run); with nothing playing it answered: {}",
                reply.text().replace('\n', " ")
            ))
        } else {
            Outcome::Fail
        };
        r.record(tool, outcome, String::new());
    }

    // Export, then an export cancelled at once.
    r.check_example("audio_export", &[]).await;
    let (_, s) = r
        .wait("audio_status", 10 * MIN, |s| {
            idle(s) && s["last_export"].is_string()
        })
        .await;
    let size = std::fs::metadata(r.root.join("book.mp3")).map_or(0, |m| m.len());
    r.record(
        "audio_export",
        if size > 0 {
            Outcome::Pass
        } else {
            Outcome::Fail
        },
        format!("book.mp3 {size} bytes; {}", s["last_export"]),
    );
    r.raw(
        "audio_export",
        json!({"output": tmp(r, "cancelled.mp3"), "format": "mp3"}),
    )
    .await;
    let cancel = r.raw("audio_cancel_export", json!({})).await;
    audio_idle(r, 5 * MIN).await;
    let gone = !r.root.join("cancelled.mp3").exists();
    let outcome = if !cancel.failed() && gone {
        Outcome::Pass
    } else if cancel.text().contains("No Audio export is running") {
        Outcome::Skipped("the export finished before the cancel arrived (said so)".into())
    } else {
        Outcome::Fail
    };
    r.record(
        "audio_cancel_export",
        outcome,
        cancel.text().replace('\n', " "),
    );

    for tool in [
        "audio_save_word_list",
        "audio_list_word_lists",
        "audio_load_word_list",
    ] {
        r.check_example(tool, &[]).await;
    }
    r.raw("audio_open_book", json!({"name": "Eval Book"})).await;
    for tool in [
        "audio_apply_word_rules",
        "audio_rename_book",
        "audio_clear_generated",
        "audio_regenerate_all",
    ] {
        r.check_example(tool, &[]).await;
    }
    audio_idle(r, 10 * MIN).await;

    // Direct speech, and audio_stop on a long one.
    let say = tmp(r, "audio-say.wav");
    r.check_for(
        "audio_say",
        json!({"text": "Hello from Kokoro.", "output": say, "voice": "af_heart", "device": "cpu"}),
        &["audio-say.wav"],
    )
    .await;
    audio_idle(r, 5 * MIN).await;
    let size = std::fs::metadata(r.root.join("audio-say.wav")).map_or(0, |m| m.len());
    r.record(
        "audio_say",
        if size > 44 {
            Outcome::Pass
        } else {
            Outcome::Fail
        },
        format!("{size} bytes"),
    );
    let long = json!({"text": "A long direct speech request. ".repeat(80),
        "output": tmp(r, "long.wav"), "voice": "af_heart", "device": "cpu"});
    r.raw("audio_say", long).await;
    r.wait("audio_status", MIN, |s| s["say"]["running"] == true)
        .await;
    r.check_example("audio_stop", &[]).await;
    let (_, s) = audio_idle(r, 2 * MIN).await;
    let ok = s["say"]["state"] == "cancelled" && !r.root.join("long.wav").exists();
    r.record(
        "audio_stop",
        if ok { Outcome::Pass } else { Outcome::Fail },
        format!("say: {}", s["say"]["state"]),
    );

    for tool in [
        "audio_paste_text",
        "audio_status",
        "audio_release_lease",
        "audio_delete_narrator",
        "audio_clear_book",
    ] {
        r.check_example(tool, &[]).await;
    }
}

async fn extras(r: &mut Real) {
    r.check_example("internet_search", &[]).await;
    r.check_example("internet_fetch", &[]).await;
    r.check_example("list_configured_mcp", &[]).await;
    // The configured server here is the mock MCP server, never one of the user's.
    r.check_example("call_configured_mcp_tool", &[]).await;
    r.check_example("read_configured_resource", &[]).await;
    r.check_example("get_configured_prompt", &[]).await;
    let embed = r.embed_model.clone();
    r.check(
        "embed_text",
        json!({"model": embed, "texts": ["a cat", "a dog"]}),
    )
    .await;
    let notes = r.root.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("pets.txt"), "Cats and dogs are popular pets.").unwrap();
    std::fs::write(notes.join("cars.txt"), "A car engine needs oil changes.").unwrap();
    r.check(
        "index_folder",
        json!({"name": "notes", "folder": tmp(r, "notes"), "model": embed}),
    )
    .await;
    r.check_for(
        "search_index",
        json!({"name": "notes", "query": "pets", "top_k": 3}),
        &["score", "pets.txt"],
    )
    .await;
    r.check_for("list_indexes", json!({}), &["notes"]).await;
    r.check_example("delete_index", &[]).await;
}

async fn engine_end(r: &mut Real) {
    if r.gpu_ours > 0 {
        r.check_example("unload_model", &[]).await;
        r.gpu_ours = 0;
    } else {
        r.check_for("unload_model", json!({"model": r.chat_model.clone()}), &[])
            .await;
    }
    r.check_example("set_load_mode", &[]).await;
    r.check_example("set_models_folder", &[]).await;
    r.check_example("refresh_models", &[]).await;
    r.check_example("stop_engine", &[]).await;
    r.check_for("engine_status", json!({}), &["\"running\":false"])
        .await;
    let reason = r.case("open_cli").not_real.unwrap();
    r.skip("open_cli", reason);
}

#![cfg(feature = "audio")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, ServiceExt as _};
use serde_json::{Value, json};
use slimllm_audio::fakes::FakeEngine;
use slimllm_audio::lease::{BoxFut, Clock, EngineHost, GpuProbe};
use slimllm_audio::{AudioDevice, Device, EngineFactory, ModelEntry, SpeechEngine};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_mcp::{AudioRuntimeOptions, ServerContext, SlimServer};
use slimllm_sound::{AudioOut, FakeOut};

#[derive(Clone, Default)]
struct Client;

impl ClientHandler for Client {}

struct TestSetup {
    _tmp: tempfile::TempDir,
    client: RunningService<rmcp::RoleClient, Client>,
    host: Arc<TestHost>,
    output: Arc<FakeOut>,
    paths: AppPaths,
}

#[derive(Default)]
struct TestHost {
    calls: Mutex<Vec<String>>,
    start_entered: tokio::sync::Notify,
    start_gate: Option<Arc<tokio::sync::Notify>>,
}

impl TestHost {
    fn record(&self, call: impl Into<String>) {
        self.calls.lock().unwrap().push(call.into());
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl EngineHost for TestHost {
    fn loaded_models(&self) -> BoxFut<'_, slimllm_core::Result<Vec<String>>> {
        Box::pin(async { Ok(vec!["chat-model".into()]) })
    }

    fn unload(&self, model: &str) -> BoxFut<'_, slimllm_core::Result<()>> {
        self.record(format!("unload {model}"));
        Box::pin(async { Ok(()) })
    }

    fn stop_engine(&self) -> BoxFut<'_, slimllm_core::Result<bool>> {
        self.record("stop");
        Box::pin(async { Ok(true) })
    }

    fn start_engine(&self) -> BoxFut<'_, slimllm_core::Result<()>> {
        self.record("start");
        self.start_entered.notify_one();
        Box::pin(async move {
            if let Some(gate) = &self.start_gate {
                gate.notified().await;
            }
            Ok(())
        })
    }
}

struct TestProbe;

impl GpuProbe for TestProbe {
    fn used_mb(&self) -> Option<u32> {
        Some(1_000)
    }
}

struct TestClock;

impl Clock for TestClock {
    fn sleep(&self, _duration: Duration) -> BoxFut<'_, ()> {
        Box::pin(async {})
    }
}

struct SlowFakeFactory;

impl EngineFactory for SlowFakeFactory {
    fn installed(&self, _config: &slimllm_audio::AudioConfig) -> Vec<ModelEntry> {
        vec![ModelEntry {
            id: "fake".into(),
            engine: "fake".into(),
            dir: PathBuf::new(),
            approx_vram_mb: 1,
        }]
    }

    fn load(
        &self,
        _model: &ModelEntry,
        _device: Device,
    ) -> slimllm_audio::Result<Box<dyn SpeechEngine>> {
        Ok(Box::new(
            FakeEngine::new().with_delay(Duration::from_millis(5)),
        ))
    }
}

async fn setup() -> TestSetup {
    setup_with(TestHost::default()).await
}

async fn setup_with(host: TestHost) -> TestSetup {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let paths = AppPaths::from_roots(tmp.path().join("config"), data_dir, None);
    std::fs::create_dir_all(paths.data_dir()).unwrap();
    let paths_copy = paths.clone();
    let mut config = Config::default();
    config.audio.device = AudioDevice::Gpu;
    let host = Arc::new(host);
    let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(100)));
    let factory_output = Arc::clone(&output);
    let server = SlimServer::new_with_audio(
        ServerContext {
            config,
            config_path: None,
            paths,
            client: ClientSettings {
                base_url: "http://127.0.0.1:1".into(),
                api_key: None,
                model: None,
            },
            exe: "slimllm-audio-test".into(),
        },
        AudioRuntimeOptions {
            factory: Arc::new(SlowFakeFactory),
            host: host.clone(),
            probe: Arc::new(TestProbe),
            clock: Arc::new(TestClock),
            output_factory: Arc::new(move || Ok(Arc::clone(&factory_output) as Arc<dyn AudioOut>)),
        },
    )
    .unwrap();
    let (server_io, client_io) = tokio::io::duplex(128 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    TestSetup {
        _tmp: tmp,
        client: Client.serve(client_io).await.unwrap(),
        host,
        output,
        paths: paths_copy,
    }
}

async fn call(setup: &TestSetup, name: &str, args: Value) -> CallToolResult {
    let mut request = CallToolRequestParams::new(name.to_owned());
    if let Value::Object(args) = args {
        request = request.with_arguments(args);
    }
    setup.client.call_tool(request).await.unwrap()
}

fn structured(result: CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    // A legacy peer gets a list only as text: `structuredContent` must be an object there.
    result.structured_content.unwrap_or_else(|| {
        let text = result.content.first().and_then(|c| c.as_text());
        text.and_then(|t| serde_json::from_str(&t.text).ok())
            .unwrap_or_default()
    })
}

async fn wait_until(setup: &TestSetup, mut ready: impl FnMut(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..200 {
        last = structured(call(setup, "audio_status", json!({})).await);
        if ready(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Audio status did not reach the expected state: {last}");
}

/// Found in 14.5: after a GPU generation, Audio spends a few seconds giving the GPU back to
/// Chat. Status already said "not active", so `audio_status` with `wait_seconds` returned at
/// once and export/save refused with "wait for generation to finish"; an agent took that as
/// a stuck state and gave up. Status now shows the hand-back and `wait_seconds` waits for it.
#[tokio::test]
async fn waiting_for_audio_covers_giving_the_gpu_back() {
    let start_gate = Arc::new(tokio::sync::Notify::new());
    let setup = setup_with(TestHost {
        start_gate: Some(Arc::clone(&start_gate)),
        ..TestHost::default()
    })
    .await;
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({"name": "Hand back", "text": "One short line."}),
        )
        .await,
    );
    structured(
        call(
            &setup,
            "audio_add_preset_narrator",
            json!({"name": "Reader", "model": "fake", "voice": "alice"}),
        )
        .await,
    );
    structured(call(&setup, "audio_set_narrator", json!({"narrator": "Reader"})).await);
    let started = structured(call(&setup, "audio_generate", json!({"device": "gpu"})).await);
    assert_eq!(started["gpu_lease"], true, "{started}");

    // Let the background watcher begin the handoff before a status call can trigger cleanup.
    tokio::time::timeout(Duration::from_secs(10), setup.host.start_entered.notified())
        .await
        .expect("the background watcher never started giving the GPU back");
    // While the GPU is being given back, a refusal describes the handoff.
    let finishing = wait_until(&setup, |s| {
        s["generation"]["active"] == false && s["starting_or_finishing"] == true
    })
    .await;
    assert_eq!(finishing["book"]["done"], 1, "{finishing}");
    let refused = call(&setup, "audio_save_book", json!({})).await;
    assert_eq!(refused.is_error, Some(true));
    assert!(
        format!("{refused:?}").contains("giving the GPU back"),
        "{refused:?}"
    );

    start_gate.notify_one();
    let done = structured(call(&setup, "audio_status", json!({"wait_seconds": 30})).await);
    assert_eq!(done["starting_or_finishing"], false, "{done}");
    assert!(done["gpu_lease"].is_null(), "{done}");
    assert_eq!(done["book"]["done"], 1, "{done}");
    structured(call(&setup, "audio_save_book", json!({})).await);
}

#[tokio::test]
async fn mcp_audio_creates_pauses_generates_saves_and_exports_with_a_fake_engine() {
    let setup = setup().await;
    let listed = structured(call(&setup, "audio_list_models", json!({})).await);
    assert_eq!(listed[0]["id"], "fake");

    structured(
        call(
            &setup,
            "audio_add_preset_narrator",
            json!({"name": "Reader", "model": "fake", "voice": "alice"}),
        )
        .await,
    );
    let text = "A short book for the MCP Audio acceptance. ".repeat(7);
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({"name": "MCP Audio Acceptance", "text": text, "split": "paragraph"}),
        )
        .await,
    );
    structured(call(&setup, "audio_set_narrator", json!({"narrator": "Reader"})).await);
    let pauses = structured(
        call(
            &setup,
            "audio_set_pauses",
            json!({"pause_line_ms": 125, "pause_sentence_ms": 50}),
        )
        .await,
    );
    assert_eq!(pauses["pause_line_ms"], 125);

    structured(call(&setup, "audio_generate", json!({"model": "fake"})).await);
    structured(call(&setup, "audio_pause", json!({})).await);
    let paused = wait_until(&setup, |status| status["generation"]["state"] == "paused").await;
    assert_eq!(paused["gpu_lease"]["held_by_this_process"], true);
    structured(call(&setup, "audio_continue", json!({})).await);
    let complete = wait_until(&setup, |status| {
        status["generation"]["active"] == false && status["gpu_lease"].is_null()
    })
    .await;
    assert_eq!(complete["book"]["done"], 1);
    assert_eq!(complete["generation"]["failed"], json!([]));
    assert!(
        complete["gpu_message"]
            .as_str()
            .unwrap()
            .contains("returned the GPU lease")
    );
    assert_eq!(setup.host.calls(), ["unload chat-model", "stop", "start"]);

    let saved = call(&setup, "audio_save_book", json!({})).await;
    structured(saved);
    let output = setup._tmp.path().join("exports").join("short.mp3");
    structured(call(&setup, "audio_export", json!({"output": output})).await);
    let exported = wait_until(&setup, |status| status["last_export"].is_string()).await;
    assert!(
        exported["last_export"]
            .as_str()
            .unwrap()
            .contains("Exported")
    );
    assert!(
        setup
            ._tmp
            .path()
            .join("exports")
            .join("short.mp3")
            .metadata()
            .unwrap()
            .len()
            > 0
    );

    let regeneration = structured(
        call(
            &setup,
            "audio_regenerate_all",
            json!({"model": "fake", "device": "cpu"}),
        )
        .await,
    );
    assert_eq!(regeneration["previously_done_marked_stale"], 1);
    assert_eq!(regeneration["device"], "cpu");
    assert_eq!(regeneration["gpu_lease"], false);
    let regenerated = wait_until(&setup, |status| {
        status["generation"]["active"] == false
            && status["starting_or_finishing"] == false
            && status["book"]["done"] == 1
    })
    .await;
    assert_eq!(regenerated["generation"]["failed"], json!([]));

    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    let line_id = book["lines"][0]["id"].as_str().unwrap();
    assert_eq!(book["lines"][0]["status"], "done");
    let edited = structured(
        call(
            &setup,
            "audio_edit_line_text",
            json!({"line_id": line_id, "text": "Edited after synthesis."}),
        )
        .await,
    );
    assert_eq!(edited["changed"], true);
    assert_eq!(edited["status"], "stale");

    let cleared = structured(call(&setup, "audio_clear_generated", json!({})).await);
    assert_eq!(cleared["changed"], 1);
    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(book["lines"][0]["status"], "none");
}

#[tokio::test]
async fn mcp_audio_edits_books_and_manages_ordered_word_lists() {
    let setup = setup().await;
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({
                "name": "Word Rules Acceptance",
                "text": "A wound word.\n\nAnother wound word.",
                "split": "paragraph"
            }),
        )
        .await,
    );
    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(book["lines"].as_array().unwrap().len(), 2);
    let line_id = book["lines"][0]["id"].as_str().unwrap();

    let edited = structured(
        call(
            &setup,
            "audio_edit_line_text",
            json!({"line_id": line_id, "text": "A wound word, revised."}),
        )
        .await,
    );
    assert_eq!(edited["changed"], true);
    assert_eq!(edited["status"], "none");

    let rules = json!([{
        "find": "wound",
        "replace": "wownd",
        "whole_word": true,
        "match_case": false
    }]);
    structured(
        call(
            &setup,
            "audio_save_word_list",
            json!({"name": "Pronunciation", "rules": rules}),
        )
        .await,
    );
    let names = structured(call(&setup, "audio_list_word_lists", json!({})).await);
    assert_eq!(names, json!(["Pronunciation"]));
    let loaded = structured(
        call(
            &setup,
            "audio_load_word_list",
            json!({"name": "Pronunciation"}),
        )
        .await,
    );
    assert_eq!(loaded, rules);
    let applied =
        structured(call(&setup, "audio_apply_word_rules", json!({"rules": loaded})).await);
    assert_eq!(applied["changed_line_ids"], json!(["1", "2"]));

    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(book["lines"][0]["text"], "A wownd word, revised.");
    assert_eq!(book["lines"][1]["text"], "Another wownd word.");
    let renamed = structured(
        call(
            &setup,
            "audio_rename_book",
            json!({"name": "Word Rules Revised"}),
        )
        .await,
    );
    assert_eq!(renamed["name"], "Word Rules Revised");
    structured(call(&setup, "audio_save_book", json!({})).await);
    let books = structured(call(&setup, "audio_list_books", json!({})).await);
    assert!(
        books
            .as_array()
            .unwrap()
            .iter()
            .any(|book| book["name"] == "Word Rules Revised")
    );
    structured(
        call(
            &setup,
            "audio_paste_text",
            json!({
                "name": "Pasted HTML Acceptance",
                "html": "<h2>First block</h2><p>Second block</p><script>hidden()</script>",
                "text": "plain fallback",
                "split": "paragraph"
            }),
        )
        .await,
    );
    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(book["lines"][0]["text"], "First block");
    assert_eq!(book["lines"][1]["text"], "Second block");
    assert_eq!(book["lines"].as_array().unwrap().len(), 2);
    let cleared = structured(call(&setup, "audio_clear_book", json!({})).await);
    assert_eq!(cleared["discarded_book"], "Pasted HTML Acceptance");
    let no_book = call(&setup, "audio_get_book", json!({})).await;
    assert_eq!(no_book.is_error, Some(true));
}

#[tokio::test]
async fn mcp_audio_clone_mode_chooses_voice_only_or_voice_and_words() {
    let setup = setup().await;
    let clip = setup._tmp.path().join("words.wav");
    write_test_wav(&clip, 3);
    std::fs::write(clip.with_extension("reference.txt"), "The clip's words.").unwrap();
    let bare = setup._tmp.path().join("bare.wav");
    write_test_wav(&bare, 3);
    let add = |name: &str, path: &PathBuf, mode: &str| json!({"name": name, "model": "fake", "path": path, "clone_mode": mode});
    let transcript = |list: &Value, name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .map(|n| n["voice"]["clip"]["transcript"].clone())
            .unwrap()
    };

    structured(
        call(
            &setup,
            "audio_add_clip_narrator",
            add("Voice", &clip, "xvector"),
        )
        .await,
    );
    let refused = call(&setup, "audio_add_clip_narrator", add("No", &bare, "icl")).await;
    assert_eq!(refused.is_error, Some(true));
    let unknown = call(&setup, "audio_add_clip_narrator", add("No", &clip, "words")).await;
    assert_eq!(unknown.is_error, Some(true));
    let list = structured(call(&setup, "audio_list_narrators", json!({})).await);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(transcript(&list, "Voice"), Value::Null);

    let changed = structured(
        call(
            &setup,
            "audio_update_narrator",
            json!({"old_name": "Voice", "clone_mode": "icl"}),
        )
        .await,
    );
    assert_eq!(changed["synthesis_changed"], true);
    let list = structured(call(&setup, "audio_list_narrators", json!({})).await);
    assert_eq!(transcript(&list, "Voice"), "The clip's words.");

    structured(
        call(
            &setup,
            "audio_add_preset_narrator",
            json!({"name": "P", "model": "fake", "voice": "alice"}),
        )
        .await,
    );
    let not_clip = call(
        &setup,
        "audio_update_narrator",
        json!({"old_name": "P", "clone_mode": "auto"}),
    )
    .await;
    assert_eq!(not_clip.is_error, Some(true));
}

#[tokio::test]
async fn mcp_audio_manages_narrator_files_settings_and_book_references() {
    let setup = setup().await;
    let clip = setup._tmp.path().join("reference.wav");
    write_test_wav(&clip, 3);
    std::fs::write(clip.with_extension("reference.txt"), "A spoken reference.").unwrap();
    let prompt = setup._tmp.path().join("converted.safetensors");
    std::fs::write(&prompt, b"converted test prompt").unwrap();

    structured(
        call(
            &setup,
            "audio_add_clip_narrator",
            json!({"name": "Clip Reader", "model": "fake", "path": clip}),
        )
        .await,
    );
    structured(
        call(
            &setup,
            "audio_add_prompt_narrator",
            json!({"name": "Prompt Reader", "model": "fake", "path": prompt}),
        )
        .await,
    );
    let narrators = structured(call(&setup, "audio_list_narrators", json!({})).await);
    assert_eq!(narrators.as_array().unwrap().len(), 2);
    assert_eq!(
        narrators[0]["voice"]["clip"]["transcript"],
        "A spoken reference."
    );
    assert!(
        narrators
            .as_array()
            .unwrap()
            .iter()
            .any(|narrator| narrator["voice"]["prompt"].is_string())
    );

    let short_clip = setup._tmp.path().join("short.wav");
    write_test_wav(&short_clip, 2);
    let rejected = call(
        &setup,
        "audio_add_clip_narrator",
        json!({"name": "Too Short", "model": "fake", "path": short_clip}),
    )
    .await;
    assert_eq!(rejected.is_error, Some(true));

    structured(
        call(
            &setup,
            "audio_create_book",
            json!({
                "name": "Narrator Settings Acceptance",
                "text": "A short line.",
                "split": "paragraph",
                "narrator": "Clip Reader"
            }),
        )
        .await,
    );
    structured(call(&setup, "audio_generate", json!({"model": "fake"})).await);
    wait_until(&setup, |status| {
        status["generation"]["active"] == false
            && status["starting_or_finishing"] == false
            && status["book"]["done"] == 1
    })
    .await;

    let updated = structured(
        call(
            &setup,
            "audio_update_narrator",
            json!({
                "old_name": "Clip Reader",
                "name": "Updated Reader",
                "model": "fake",
                "preset": "alice",
                "speed": 1.25,
                "pitch_semitones": 2.0,
                "style": "warm",
                "color": [10, 20, 30, 255],
                "accent": "uk",
                "gender": "f"
            }),
        )
        .await,
    );
    assert_eq!(updated["renamed"], true);
    assert_eq!(updated["synthesis_changed"], true);
    assert_eq!(updated["renamed_lines"], 1);
    assert_eq!(updated["stale_lines"], 1);
    let narrators = structured(call(&setup, "audio_list_narrators", json!({})).await);
    let changed_narrator = narrators
        .as_array()
        .unwrap()
        .iter()
        .find(|narrator| narrator["name"] == "Updated Reader")
        .unwrap();
    assert_eq!(changed_narrator["voice"]["preset"], "alice");
    assert_eq!(changed_narrator["speed"], 1.25);
    assert_eq!(changed_narrator["pitch_semitones"], 2.0);
    assert_eq!(changed_narrator["style"], "warm");
    assert_eq!(changed_narrator["color"], json!([10, 20, 30, 255]));
    assert_eq!(changed_narrator["accent"], "uk");
    assert_eq!(changed_narrator["gender"], "f");
    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(book["lines"][0]["narrator"], "Updated Reader");
    assert_eq!(book["lines"][0]["status"], "stale");
    let deleted = structured(
        call(
            &setup,
            "audio_delete_narrator",
            json!({"name": "Updated Reader"}),
        )
        .await,
    );
    assert_eq!(deleted["cleared_lines"], 1);
    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert!(book["lines"][0]["narrator"].is_null());
    assert!(book["lines"][0]["audio_narrator"].is_null());
}

#[tokio::test]
async fn mcp_audio_conversion_reports_missing_input_and_status() {
    let setup = setup().await;
    let missing = setup._tmp.path().join("missing.pt");
    let result = call(&setup, "audio_convert_models", json!({"path": missing})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(format!("{result:?}").contains("no such file or folder"));
    let status = structured(call(&setup, "audio_status", json!({})).await);
    assert_eq!(status["generation"]["state"], "failed");
    assert!(status["generation"]["error"].is_string());
}

#[tokio::test]
async fn mcp_audio_plays_selected_lines_and_supports_transport_controls() {
    let setup = setup().await;
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({
                "name": "Playback Acceptance",
                "text": "First playable line.\n\nSecond playable line.",
                "split": "paragraph"
            }),
        )
        .await,
    );
    structured(
        call(
            &setup,
            "audio_add_preset_narrator",
            json!({"name": "Reader", "model": "fake", "voice": "alice"}),
        )
        .await,
    );
    structured(call(&setup, "audio_set_narrator", json!({"narrator": "Reader"})).await);
    structured(
        call(
            &setup,
            "audio_generate",
            json!({"model": "fake", "device": "cpu"}),
        )
        .await,
    );
    wait_until(&setup, |status| {
        status["generation"]["active"] == false
            && status["starting_or_finishing"] == false
            && status["book"]["done"] == 2
    })
    .await;

    let book = structured(call(&setup, "audio_get_book", json!({})).await);
    let selected_id = book["lines"][1]["id"].as_str().unwrap();
    let started = structured(call(&setup, "audio_play", json!({"line_ids": [selected_id]})).await);
    assert_eq!(started["from_start"], false);
    assert_eq!(started["lines"], 1);
    for _ in 0..100 {
        if !setup.output.played_chunks().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!setup.output.played_chunks().is_empty());

    structured(call(&setup, "audio_playback_pause", json!({})).await);
    let paused = wait_until(&setup, |status| status["playback"]["paused"] == true).await;
    assert_eq!(paused["playback"]["mode"], "files");
    structured(call(&setup, "audio_playback_resume", json!({})).await);
    structured(call(&setup, "audio_playback_stop", json!({})).await);
    let stopped = structured(call(&setup, "audio_status", json!({})).await);
    assert_eq!(stopped["playback"]["active"], false);
    assert_eq!(stopped["playback"]["state"], "stopped");

    let from_start = structured(call(&setup, "audio_play", json!({})).await);
    assert_eq!(from_start["from_start"], true);
    assert_eq!(from_start["lines"], 2);
    structured(call(&setup, "audio_playback_stop", json!({})).await);
}

#[tokio::test]
async fn mcp_audio_play_follows_a_running_generation() {
    let setup = setup().await;
    let text = (1..=12)
        .map(|n| format!("Followed line number {n} has a few words."))
        .collect::<Vec<_>>()
        .join("\n\n");
    let book = json!({"name": "Follow", "text": text, "split": "paragraph"});
    structured(call(&setup, "audio_create_book", book).await);
    let reader = json!({"name": "Reader", "model": "fake", "voice": "alice"});
    structured(call(&setup, "audio_add_preset_narrator", reader).await);
    structured(call(&setup, "audio_set_narrator", json!({"narrator": "Reader"})).await);
    structured(call(&setup, "audio_generate", json!({})).await);
    let started = structured(call(&setup, "audio_play", json!({})).await);
    assert_eq!(started["following_generation"], true);
    let first = started["lines"].as_u64().unwrap();
    assert!(first < 12, "generation had already finished: {started}");

    let status = wait_until(&setup, |status| status["playback"]["total"] == 12).await;
    assert_eq!(status["playback"]["active"], true);
    structured(call(&setup, "audio_playback_stop", json!({})).await);
}

#[tokio::test]
async fn mcp_audio_live_stream_uses_fake_output_and_stops_generation() {
    let setup = setup().await;
    // Forty lines (about 30 s of fake playback) so the book cannot finish playing before
    // the pause, resume and stop calls arrive on a busy machine; the test stops it itself.
    let text = (1..=40)
        .map(|n| format!("Streamed line number {n}."))
        .collect::<Vec<_>>()
        .join("\n\n");
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({
                "name": "Live Playback Acceptance",
                "text": text,
                "split": "paragraph"
            }),
        )
        .await,
    );
    structured(
        call(
            &setup,
            "audio_add_preset_narrator",
            json!({"name": "Reader", "model": "fake", "voice": "alice"}),
        )
        .await,
    );
    structured(call(&setup, "audio_set_narrator", json!({"narrator": "Reader"})).await);

    let started = structured(
        call(
            &setup,
            "audio_live_stream",
            json!({"model": "fake", "device": "gpu"}),
        )
        .await,
    );
    assert_eq!(started["device"], "gpu");
    assert_eq!(started["gpu_lease"], true);
    let live_status = structured(call(&setup, "audio_status", json!({})).await);
    assert_eq!(live_status["playback"]["mode"], "live");

    for _ in 0..100 {
        if !setup.output.played_chunks().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!setup.output.played_chunks().is_empty());
    structured(call(&setup, "audio_playback_pause", json!({})).await);
    let paused = wait_until(&setup, |status| status["playback"]["paused"] == true).await;
    assert_eq!(paused["playback"]["mode"], "live");
    structured(call(&setup, "audio_playback_resume", json!({})).await);
    structured(call(&setup, "audio_playback_stop", json!({})).await);
    let stopped = wait_until(&setup, |status| {
        status["generation"]["active"] == false
            && status["playback"]["active"] == false
            && status["gpu_lease"].is_null()
    })
    .await;
    assert_eq!(stopped["playback"]["state"], "stopped");
    assert_eq!(setup.host.calls(), ["unload chat-model", "stop", "start"]);
}

#[tokio::test]
async fn mcp_audio_says_to_wav_and_audio_stop_cancels_a_long_say() {
    let setup = setup().await;
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({
                "name": "Unchanged By Direct Say",
                "text": "This book stays open while direct speech writes a separate file."
            }),
        )
        .await,
    );
    let output = setup._tmp.path().join("direct-speech").join("hello.wav");
    let started = structured(
        call(
            &setup,
            "audio_say",
            json!({
                "text": "Hello from direct Audio speech.",
                "output": output,
                "model": "fake",
                "voice": "alice",
                "device": "cpu"
            }),
        )
        .await,
    );
    assert_eq!(started["started"], true);
    assert_eq!(started["device"], "cpu");
    let complete = wait_until(&setup, |status| {
        status["say"]["running"] == false && status["say"]["state"] == "complete"
    })
    .await;
    assert!(complete["say"]["error"].is_null());
    assert!(output.exists());
    let (samples, sample_rate) = slimllm_audio::wavio::read_wav(&output).unwrap();
    assert_eq!(sample_rate, 24_000);
    assert!(!samples.is_empty());

    let refused = call(
        &setup,
        "audio_say",
        json!({
            "text": "No overwrite without approval.",
            "output": output,
            "model": "fake",
            "voice": "alice",
            "device": "cpu"
        }),
    )
    .await;
    assert_eq!(refused.is_error, Some(true));

    structured(
        call(
            &setup,
            "audio_say",
            json!({
                "text": "Approved replacement audio.",
                "output": output,
                "model": "fake",
                "voice": "alice",
                "device": "cpu",
                "overwrite": true
            }),
        )
        .await,
    );
    wait_until(&setup, |status| {
        status["say"]["running"] == false && status["say"]["state"] == "complete"
    })
    .await;
    let (replacement_samples, _) = slimllm_audio::wavio::read_wav(&output).unwrap();
    assert!(!replacement_samples.is_empty());
    let open_book = structured(call(&setup, "audio_get_book", json!({})).await);
    assert_eq!(open_book["name"], "Unchanged By Direct Say");
    assert_eq!(open_book["lines"][0]["status"], "none");

    let long_output = setup
        ._tmp
        .path()
        .join("direct-speech")
        .join("cancelled.wav");
    structured(
        call(
            &setup,
            "audio_say",
            json!({
                "text": "A long cancellable direct speech request. ".repeat(80),
                "output": long_output,
                "model": "fake",
                "voice": "alice",
                "device": "gpu"
            }),
        )
        .await,
    );
    wait_until(&setup, |status| {
        status["say"]["running"] == true && status["gpu_lease"]["held_by_this_process"] == true
    })
    .await;
    let stopped = structured(call(&setup, "audio_stop", json!({})).await);
    assert_eq!(stopped["gpu_lease_will_be_returned"], true);
    let cancelled = wait_until(&setup, |status| {
        status["say"]["running"] == false && status["gpu_lease"].is_null()
    })
    .await;
    assert_eq!(cancelled["say"]["state"], "cancelled");
    assert!(!long_output.exists());
    assert_eq!(setup.host.calls(), ["unload chat-model", "stop", "start"]);
}

#[tokio::test]
async fn mcp_audio_release_lease_reports_when_no_lease_is_held() {
    let setup = setup().await;
    let released = structured(call(&setup, "audio_release_lease", json!({})).await);
    assert_eq!(released["released"], false);
    assert_eq!(released["message"], "Audio does not hold the GPU.");
}

#[tokio::test]
async fn mcp_audio_release_lease_names_an_images_owner() {
    use slimllm_core::engine::lease::{Lease, Owner, write_lease};
    let setup = setup().await;
    write_lease(&setup.paths, &Lease::new(Owner::Images, "m")).expect("write lease");
    let result = call(&setup, "audio_release_lease", json!({})).await;
    assert_eq!(result.is_error, Some(true));
    let text = format!("{:?}", result.content);
    assert!(
        text.contains("The graphics card is held by Images. Release it with `slimllm image release` (the Images tool: image_release)."),
        "{text}"
    );
}

#[tokio::test]
async fn mcp_audio_release_lease_releases_an_audio_owned_lease() {
    use slimllm_core::engine::lease::{Lease, write_lease};
    let setup = setup().await;
    let mut lease = Lease::for_this_process("m");
    lease.pid = 0x7fff_fff0; // no such process: stale
    lease.pid_name = None;
    write_lease(&setup.paths, &lease).expect("write lease");
    let released = structured(call(&setup, "audio_release_lease", json!({})).await);
    assert_eq!(released["released"], true);
}

#[tokio::test]
async fn mcp_audio_refuses_bare_file_names_for_written_files() {
    let setup = setup().await;
    structured(
        call(
            &setup,
            "audio_create_book",
            json!({"name": "Relative Paths", "text": "One line."}),
        )
        .await,
    );
    let say = call(
        &setup,
        "audio_say",
        json!({"text": "Hi.", "output": "hello.wav", "model": "fake", "voice": "alice", "device": "cpu"}),
    )
    .await;
    assert_eq!(say.is_error, Some(true));
    let export = call(&setup, "audio_export", json!({"output": "book.mp3"})).await;
    assert_eq!(export.is_error, Some(true));
    for result in [&say, &export] {
        let text = format!("{:?}", result.content);
        assert!(text.contains("full"), "{text}");
    }
    assert!(!std::path::Path::new("hello.wav").exists());
}

fn write_test_wav(path: &std::path::Path, seconds: u32) {
    let sample_rate = 16_000u32;
    let data_bytes = sample_rate * seconds * 2;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    bytes.resize(44 + data_bytes as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

#[tokio::test]
async fn mcp_audio_model_picker_lists_registers_and_refuses() {
    let setup = setup().await;
    let catalog = structured(call(&setup, "audio_model_catalog", json!({})).await);
    let models = catalog["models"].as_array().unwrap();
    let defaults: Vec<_> = models.iter().filter(|m| m["default"] == true).collect();
    assert_eq!(defaults.len(), 1);
    assert_eq!(defaults[0]["id"], "kokoro-82m");
    assert_eq!(defaults[0]["availability"]["state"], "download");
    assert_eq!(catalog["hugging_face_token_saved"], false);
    let indextts = models.iter().find(|m| m["id"] == "indextts2").unwrap();
    let licence = indextts["licence"].as_str().unwrap();
    assert!(licence.contains("Bilibili") && licence.contains("CC-BY-NC-4.0"));

    let unknown = call(&setup, "audio_download_model", json!({"id": "nope"})).await;
    assert_eq!(unknown.is_error, Some(true));
    let idle = call(&setup, "audio_cancel_download", json!({})).await;
    assert_eq!(idle.is_error, Some(true), "nothing to cancel");

    let own = tempfile::tempdir().unwrap();
    std::fs::write(
        own.path().join("config.json"),
        r#"{"model_type":"vibevoice"}"#,
    )
    .unwrap();
    std::fs::write(own.path().join("model.safetensors"), b"x").unwrap();
    std::fs::write(own.path().join("tokenizer.json"), b"{}").unwrap();
    let relative = call(&setup, "audio_add_own_model", json!({"folder": "model"})).await;
    assert_eq!(relative.is_error, Some(true));
    let added = structured(
        call(
            &setup,
            "audio_add_own_model",
            json!({"folder": own.path().display().to_string(), "name": "Mine"}),
        )
        .await,
    );
    assert_eq!(added["id"], "own-mine");
    let catalog = structured(call(&setup, "audio_model_catalog", json!({})).await);
    assert!(
        catalog["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "own-mine" && m["own"] == true)
    );
    let ids: Vec<String> = structured(call(&setup, "audio_list_models", json!({})).await)
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect();
    // The test factory lists only its fake model; the real factory adds own folders.
    assert!(ids.contains(&"fake".to_owned()));
    structured(call(&setup, "audio_remove_own_model", json!({"id": "own-mine"})).await);
    assert!(
        own.path().join("model.safetensors").is_file(),
        "folder untouched"
    );
    let forget = structured(call(&setup, "audio_forget_token", json!({})).await);
    assert_eq!(forget["deleted"], false);
}

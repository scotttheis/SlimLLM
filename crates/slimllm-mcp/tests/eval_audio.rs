//! Task 14.2 part (c): every Audio tool, table-driven from `tests/eval/cases.rs`, with a slow
//! fake speech engine and a fake sound output (no models, no GPU, no speakers; `eval/server.rs`).
//! Audio jobs run in the background, not inside the MCP call, so "cancel" here means the
//! tools that stop them (`audio_stop`, `audio_playback_stop`, `audio_cancel_export`).
//! Downloads cannot succeed here: the model list is built in and points at Hugging Face.
//! 14.4 downloads the small Kokoro model for real into a temporary folder and cancels one.
#![cfg(feature = "audio")]

mod eval;

use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use eval::calls::{Reply, call, everything, example_with, part, still_answers};
use eval::cases::{Area, Case};
use eval::server::{EvalServer, start_with};

/// Files the examples name under `{tmp}`.
fn write_fixtures(tmp: &Path) {
    std::fs::write(tmp.join("book.txt"), "First line.\n\nSecond line.\n").unwrap();
    write_wav(&tmp.join("clip.wav"), 3);
    std::fs::write(tmp.join("clip.reference.txt"), "A spoken reference.").unwrap();
    std::fs::write(tmp.join("prompt.safetensors"), b"converted test prompt").unwrap();
    let own = tmp.join("own-model");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("config.json"), r#"{"model_type":"vibevoice"}"#).unwrap();
    std::fs::write(own.join("model.safetensors"), b"x").unwrap();
    std::fs::write(own.join("tokenizer.json"), b"{}").unwrap();
    write_pt(&tmp.join("model.pt"));
}

/// A silent 16-bit mono WAV file.
fn write_wav(path: &Path, seconds: u32) {
    let rate = 16_000u32;
    let data = rate * seconds * 2;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b.resize(44 + data as usize, 0);
    std::fs::write(path, b).unwrap();
}

/// A PyTorch file holding `{"weight": tensor([1.0, 2.0])}`, written by hand (pickle
/// protocol 2 in a zip, as `slimllm-audio/src/convert_tests.rs` does) so no Python is needed.
fn write_pt(path: &Path) {
    let mut p = vec![0x80, 2, b'}', b'('];
    let text = |p: &mut Vec<u8>, s: &str| {
        p.push(b'X');
        p.extend((s.len() as u32).to_le_bytes());
        p.extend(s.as_bytes());
    };
    text(&mut p, "weight");
    p.extend(b"ctorch._utils\n_rebuild_tensor_v2\n((");
    text(&mut p, "storage");
    p.extend(b"ctorch\nFloatStorage\n");
    text(&mut p, "0");
    text(&mut p, "cpu");
    p.push(b'J');
    p.extend(2i32.to_le_bytes());
    p.extend([b't', b'Q', b'K', 0, b'(', b'J']);
    p.extend(2i32.to_le_bytes());
    p.extend(b"t(J");
    p.extend(1i32.to_le_bytes());
    p.extend([b't', 0x89, b')', b't', b'R', b'u', b'.']);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("arch/data.pkl", stored).unwrap();
    zip.write_all(&p).unwrap();
    zip.start_file("arch/data/0", stored).unwrap();
    let raw: Vec<u8> = [1.0f32, 2.0].iter().flat_map(|x| x.to_le_bytes()).collect();
    zip.write_all(&raw).unwrap();
    zip.finish().unwrap();
}

/// Polls `audio_status` until `ready` holds (no fixed sleeps); fails after 60 s, which leaves
/// room for a slow build machine.
async fn wait_status(server: &EvalServer, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let now = call(server, "audio_status", json!({})).await.data();
        if ready(&now) {
            return now;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no {what}: {now}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn idle(s: &Value) -> bool {
    s["generation"]["active"] != true
        && s["say"]["running"] != true
        && s["playback"]["active"] != true
        && s["export"].is_null()
}

/// One pass over the Audio tools in a working order, checking each reply against the case table.
struct Run<'a> {
    server: &'a EvalServer,
    table: Vec<Case>,
    called: Vec<&'static str>,
    line_id: String,
    own_id: String,
    problems: Vec<String>,
}

impl Run<'_> {
    /// Calls `tool` with its case example and checks the reply holds the case's `expect`.
    async fn check(&mut self, tool: &'static str) -> Reply {
        let case = self.table.iter().find(|c| c.tool == tool).unwrap().clone();
        let fill = [
            ("{line_id}", self.line_id.as_str()),
            ("{own_model_id}", self.own_id.as_str()),
        ];
        let reply = call(self.server, tool, example_with(&case, self.server, &fill)).await;
        let text = reply.text();
        let short: String = text.chars().take(300).collect();
        if reply.failed() {
            self.problems.push(format!("{tool}: failed: {short}"));
        }
        for want in case.expect {
            if !text.contains(want) {
                self.problems
                    .push(format!("{tool}: no {want:?} in: {short}"));
            }
        }
        self.called.push(tool);
        reply
    }

    /// A tool the fixture cannot run successfully: it must fail, naming `why`.
    async fn refused(&mut self, tool: &'static str, args: Value, why: &str) {
        let reply = call(self.server, tool, args).await;
        if !(reply.failed() && reply.text().contains(why)) {
            self.problems
                .push(format!("{tool}: expected {why:?}, got: {}", reply.text()));
        }
        self.called.push(tool);
    }

    async fn setup(&self, tool: &str, args: Value) -> Value {
        let reply = call(self.server, tool, args).await;
        assert!(!reply.failed(), "setup {tool}: {}", reply.text());
        reply.data()
    }

    async fn wait(&self, what: &str, ready: impl Fn(&Value) -> bool) -> Value {
        wait_status(self.server, what, ready).await
    }
}

#[tokio::test]
async fn part_c_audio_tools_answer_correctly() {
    let server = start_with(everything(false)).await;
    let tmp = server._tmp.path().to_path_buf();
    write_fixtures(&tmp);
    let mut r = Run {
        server: &server,
        table: part(Area::Audio),
        called: Vec::new(),
        line_id: String::new(),
        own_id: String::new(),
        problems: Vec::new(),
    };

    // Models, narrators.
    r.check("audio_model_catalog").await;
    r.check("audio_download_status").await;
    r.refused(
        "audio_download_model",
        json!({"id": "no-such-model"}),
        "no-such-model",
    )
    .await;
    r.refused("audio_cancel_download", json!({}), "No download is running")
        .await;
    r.own_id = r.check("audio_add_own_model").await.data()["id"]
        .as_str()
        .unwrap_or_default()
        .into();
    r.check("audio_remove_own_model").await;
    assert!(
        tmp.join("own-model/model.safetensors").is_file(),
        "the folder must stay"
    );
    r.check("audio_forget_token").await;
    assert!(
        !tmp.join("data/hf_token.txt").exists(),
        "the token file must be gone"
    );
    r.check("audio_list_models").await;
    r.check("audio_rename_model").await;
    r.check("audio_list_narrators").await;
    for tool in [
        "audio_add_preset_narrator",
        "audio_add_clip_narrator",
        "audio_add_prompt_narrator",
        "audio_update_narrator",
    ] {
        r.check(tool).await;
    }
    let narrators = r.setup("audio_list_narrators", json!({})).await.to_string();
    assert!(
        ["Reader", "Clip", "Prompt"]
            .iter()
            .all(|n| narrators.contains(n)),
        "{narrators}"
    );

    // Books.
    r.check("audio_list_books").await;
    for tool in [
        "audio_create_book",
        "audio_set_narrator",
        "audio_set_pauses",
    ] {
        r.check(tool).await;
    }
    r.line_id = r.check("audio_get_book").await.data()["lines"][0]["id"]
        .as_str()
        .unwrap_or_default()
        .into();
    r.check("audio_edit_line_text").await;
    r.check("audio_save_book").await;
    r.check("audio_import_file").await;
    r.check("audio_open_book").await;
    let book = r.setup("audio_get_book", json!({})).await;
    assert_eq!(
        book["lines"][0]["text"], "Changed line.",
        "open_book must load the saved edit"
    );
    r.check("audio_regenerate_line").await;
    let s = r.wait("line 1 done", idle).await;
    assert_eq!(s["book"]["done"], 1, "{s}");

    // Generation transport on a long book.
    let text: Vec<String> = (1..=40)
        .map(|n| format!("This is line {n} of the long eval book."))
        .collect();
    r.setup(
        "audio_create_book",
        json!({"name": "Long", "text": text.join("\n\n"), "narrator": "Reader"}),
    )
    .await;
    r.check("audio_generate").await;
    r.check("audio_pause").await;
    r.wait("paused generation", |s| {
        s["generation"]["state"] == "paused"
    })
    .await;
    r.check("audio_continue").await;
    let s = r.wait("finished generation", idle).await;
    assert_eq!(s["book"]["done"], 40, "{s}");

    // Playback transport.
    r.check("audio_play").await;
    r.wait("playing", |s| s["playback"]["active"] == true).await;
    r.check("audio_playback_pause").await;
    r.wait("paused playback", |s| s["playback"]["paused"] == true)
        .await;
    r.check("audio_playback_resume").await;
    r.check("audio_playback_stop").await;
    r.wait("stopped playback", idle).await;
    r.setup("audio_clear_generated", json!({})).await;
    r.check("audio_live_stream").await;
    r.wait("live stream playing", |s| s["playback"]["active"] == true)
        .await;
    r.setup("audio_playback_stop", json!({})).await;
    r.wait("live stream stopped", idle).await;

    // Export, then an export cancelled at once (or, if it already finished, said so).
    r.setup("audio_generate", json!({"device": "cpu"})).await;
    // 14.5: one audio_status call with wait_seconds returns when generation has finished
    // (agents had called it a dozen times in a row).
    let s = r.setup("audio_status", json!({"wait_seconds": 60})).await;
    assert_eq!(s["generation"]["active"], false, "{s}");
    assert_eq!(s["book"]["done"], 40, "{s}");
    r.check("audio_export").await;
    let s = r
        .wait("export", |s| idle(s) && s["last_export"].is_string())
        .await;
    assert!(
        s["last_export"].as_str().unwrap().contains("Exported"),
        "{s}"
    );
    assert!(tmp.join("book.mp3").metadata().unwrap().len() > 0);
    let second = tmp.join("cancelled.mp3").display().to_string();
    r.setup("audio_export", json!({"output": second, "format": "mp3"}))
        .await;
    let cancel = call(&server, "audio_cancel_export", json!({})).await;
    r.called.push("audio_cancel_export");
    let s = r.wait("export end", idle).await;
    if cancel.failed() {
        // Finished before the cancel arrived: the error must say so, and the file is complete.
        assert!(
            cancel.text().contains("No Audio export is running"),
            "{}",
            cancel.text()
        );
        assert!(
            s["last_export"].as_str().unwrap().contains("Exported"),
            "{s}"
        );
        println!("audio_cancel_export: the export finished first");
    } else {
        assert!(cancel.text().contains("cancel"), "{}", cancel.text());
        assert!(
            !tmp.join("cancelled.mp3").exists(),
            "a cancelled export left its file"
        );
    }

    // Word lists and book edits.
    for tool in [
        "audio_save_word_list",
        "audio_list_word_lists",
        "audio_load_word_list",
    ] {
        r.check(tool).await;
    }
    r.setup("audio_open_book", json!({"name": "Eval Book"}))
        .await;
    r.check("audio_apply_word_rules").await;
    r.check("audio_rename_book").await;
    r.check("audio_clear_generated").await;
    r.check("audio_regenerate_all").await;
    r.wait("regenerated", idle).await;

    // Direct speech, and audio_stop on a long one.
    r.check("audio_say").await;
    r.wait("say done", idle).await;
    assert!(
        tmp.join("say.wav").metadata().unwrap().len() > 44,
        "say.wav is empty"
    );
    let long = json!({"text": "A long direct speech request. ".repeat(80),
        "output": tmp.join("long.wav").display().to_string(), "voice": "alice", "device": "cpu"});
    r.setup("audio_say", long).await;
    r.wait("long say running", |s| s["say"]["running"] == true)
        .await;
    r.check("audio_stop").await;
    let s = r.wait("say stopped", idle).await;
    assert_eq!(s["say"]["state"], "cancelled", "{s}");
    assert!(
        !tmp.join("long.wav").exists(),
        "a cancelled say left its file"
    );

    // The rest.
    let converted = r.check("audio_convert_models").await.data();
    assert_eq!(converted["converted"], 1, "{converted}");
    r.wait("conversion done", idle).await;
    for tool in [
        "audio_paste_text",
        "audio_status",
        "audio_release_lease",
        "audio_delete_narrator",
        "audio_clear_book",
    ] {
        r.check(tool).await;
    }

    let mut missing: Vec<&str> = r
        .table
        .iter()
        .map(|c| c.tool)
        .filter(|t| !r.called.contains(t))
        .collect();
    missing.sort_unstable();
    assert!(missing.is_empty(), "Audio tools not called: {missing:?}");
    assert!(r.problems.is_empty(), "{}", r.problems.join("\n"));
    still_answers(&server).await;
}

/// Nothing found: unknown books, files, lines, word lists, narrators and models are readable
/// errors naming what was missing; tools that need an open book say so when none is open.
#[tokio::test]
async fn part_c_nothing_found_is_reported() {
    let server = start_with(everything(false)).await;
    let mut problems: Vec<String> = Vec::new();
    let tmp = server._tmp.path().display().to_string().replace('\\', "/");
    let named = [
        (
            "audio_open_book",
            json!({"name": "No Such Book"}),
            "No Such Book",
        ),
        (
            "audio_import_file",
            json!({"name": "X", "path": format!("{tmp}/missing.txt")}),
            "missing.txt",
        ),
        ("audio_load_word_list", json!({"name": "nolist"}), "nolist"),
        ("audio_delete_narrator", json!({"name": "Nobody"}), "Nobody"),
        (
            "audio_update_narrator",
            json!({"old_name": "Nobody", "speed": 1.0}),
            "Nobody",
        ),
        (
            "audio_remove_own_model",
            json!({"id": "own-nothing"}),
            "own-nothing",
        ),
        (
            "audio_download_model",
            json!({"id": "no-such-model"}),
            "no-such-model",
        ),
        (
            "audio_add_preset_narrator",
            json!({"name": "N", "model": "nomodel", "voice": "alice"}),
            "nomodel",
        ),
        (
            "audio_convert_models",
            json!({"path": format!("{tmp}/missing.pt")}),
            "missing.pt",
        ),
    ];
    for (tool, args, name) in named {
        let reply = call(&server, tool, args).await;
        if !(reply.failed() && reply.text().contains(name)) {
            problems.push(format!("{tool}: {}", reply.text()));
        }
    }
    // No book is open yet.
    for case in part(Area::Audio) {
        let needs_book = [
            "audio_get_book",
            "audio_save_book",
            "audio_rename_book",
            "audio_clear_generated",
            "audio_set_pauses",
            "audio_set_narrator",
            "audio_apply_word_rules",
            "audio_generate",
            "audio_regenerate_all",
            "audio_play",
            "audio_live_stream",
            "audio_export",
            "audio_edit_line_text",
            "audio_regenerate_line",
            "audio_clear_book",
        ];
        if !needs_book.contains(&case.tool) {
            continue;
        }
        let args = example_with(&case, &server, &[("{line_id}", "1")]);
        let reply = call(&server, case.tool, args).await;
        if !(reply.failed() && reply.text().to_lowercase().contains("book")) {
            problems.push(format!("{} with no book open: {}", case.tool, reply.text()));
        }
    }
    // Unknown line ids in an open book.
    call(
        &server,
        "audio_create_book",
        json!({"name": "B", "text": "One."}),
    )
    .await;
    for tool in ["audio_edit_line_text", "audio_regenerate_line"] {
        let reply = call(
            &server,
            tool,
            json!({"line_id": "999", "text": "x", "device": "cpu"}),
        )
        .await;
        if !(reply.failed() && reply.text().contains("999")) {
            problems.push(format!("{tool} line 999: {}", reply.text()));
        }
    }
    assert!(
        problems.is_empty(),
        "{}",
        problems.join(
            "
"
        )
    );
    still_answers(&server).await;
}

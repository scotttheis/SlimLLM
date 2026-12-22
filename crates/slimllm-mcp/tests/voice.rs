#![cfg(feature = "voice")]
//! Voice MCP tools (task 10.5) against fake engines: no models, no sound card.

use std::path::Path;
use std::sync::Arc;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, ServiceExt as _};
use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_mcp::{ServerContext, SlimServer, VoiceToolOptions};
use slimllm_voice::fakes::{FakeFactory, FakeIn, FakeOut, FakeStt};
use slimllm_voice::prepare::VoiceEncoder;
use slimllm_voice::traits::{AudioIn, AudioOut, EngineFactory, Stt, Tts, Vad};

#[derive(Clone, Default)]
struct Client;

impl ClientHandler for Client {}

/// The fake factory, but its listener answers with a fixed sentence.
struct Factory {
    inner: FakeFactory,
}

impl EngineFactory for Factory {
    fn audio_in(&self, _c: &VoiceConfig) -> slimllm_voice::Result<Box<dyn AudioIn>> {
        // One second of a quiet tone, then the "microphone" ends.
        let frames = (0..32)
            .map(|_| [0.05f32; slimllm_voice::traits::FRAME_SAMPLES])
            .collect();
        Ok(Box::new(FakeIn::new(frames)))
    }
    fn audio_out(&self, c: &VoiceConfig) -> slimllm_voice::Result<Arc<dyn AudioOut>> {
        self.inner.audio_out(c)
    }
    fn vad(&self, c: &VoiceConfig) -> slimllm_voice::Result<Box<dyn Vad>> {
        self.inner.vad(c)
    }
    fn stt(&self, _c: &VoiceConfig) -> slimllm_voice::Result<Box<dyn Stt>> {
        Ok(Box::new(FakeStt::new(["the cat sat on the mat"])))
    }
    fn tts(&self, c: &VoiceConfig) -> slimllm_voice::Result<Box<dyn Tts>> {
        self.inner.tts(c)
    }
}

struct Encoder;

impl VoiceEncoder for Encoder {
    fn encode_to_file(&mut self, _pcm: &[f32], out: &Path) -> slimllm_voice::Result<()> {
        std::fs::write(out, b"fake voice").map_err(|source| slimllm_voice::VoiceError::Io {
            path: out.to_path_buf(),
            source,
        })
    }
}

struct Setup {
    tmp: tempfile::TempDir,
    client: RunningService<rmcp::RoleClient, Client>,
    out: Arc<FakeOut>,
}

async fn setup(enabled: bool) -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let mut config = Config::default();
    config.voice.enabled = enabled;
    config.voice.voice = "alba".into();
    config.voice.voices_dir = Some(tmp.path().join("voices"));
    let inner = FakeFactory::new();
    let out = Arc::clone(&inner.out);
    let options = VoiceToolOptions {
        factory: Arc::new(Factory { inner }),
        encoder: Arc::new(|_models: &Path| Ok(Box::new(Encoder) as Box<dyn VoiceEncoder>)),
        cloning_revision: "test".into(),
    };
    let server = SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "slimllm-voice-test".into(),
    })
    .unwrap()
    .with_voice(options);
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = Client.serve(client_io).await.unwrap();
    Setup { tmp, client, out }
}

async fn call(setup: &Setup, name: &'static str, args: Value) -> CallToolResult {
    let mut request = CallToolRequestParams::new(name);
    if let Value::Object(map) = args {
        request = request.with_arguments(map);
    }
    setup.client.call_tool(request).await.unwrap()
}

fn data(result: &CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{result:?}");
    result.structured_content.clone().unwrap_or(Value::Null)
}

fn failed(result: &CallToolResult) -> String {
    assert_eq!(result.is_error, Some(true), "{result:?}");
    format!("{:?}", result.content)
}

fn write_clip(path: &Path, seconds: f32) {
    let rate = 24_000;
    let samples: Vec<f32> = (0..(seconds * rate as f32) as usize)
        .map(|i| (i as f32 * 0.05).sin() * 0.3)
        .collect();
    slimllm_voice::sound::wav::write_wav(path, rate, &samples).unwrap();
}

#[tokio::test]
async fn say_writes_a_wav_and_refuses_to_overwrite_without_consent() {
    let setup = setup(true).await;
    let out = setup.tmp.path().join("hello.wav");
    let args = json!({"text": "Hello there.", "output": out.display().to_string()});
    let first = data(&call(&setup, "voice_say", args.clone()).await);
    assert_eq!(first["played"], false);
    assert!(first["audio_seconds"].as_f64().unwrap() > 0.0);
    assert!(out.is_file());
    let again = failed(&call(&setup, "voice_say", args).await);
    assert!(again.contains("overwrite=true"), "{again}");
    let replaced = json!({"text": "Hi.", "output": out.display().to_string(), "overwrite": true});
    data(&call(&setup, "voice_say", replaced).await);
    assert!(
        setup.out.played().is_empty(),
        "nothing went to the speakers"
    );
}

#[tokio::test]
async fn say_without_output_plays_on_the_speakers() {
    let setup = setup(true).await;
    let spoken = data(&call(&setup, "voice_say", json!({"text": "Out loud."})).await);
    assert_eq!(spoken["played"], true);
    assert!(spoken["audio_seconds"].as_f64().unwrap() > 0.0);
    // The fake speaker never drains by itself, so the tool stopped it after the margin.
    assert_eq!(setup.out.stop_count(), 1);
}

#[tokio::test]
async fn say_refuses_bad_input() {
    let setup = setup(true).await;
    let unknown = failed(&call(&setup, "voice_say", json!({"text": "x", "voice": "nobody"})).await);
    assert!(unknown.contains("Unknown voice 'nobody'"), "{unknown}");
    let relative =
        failed(&call(&setup, "voice_say", json!({"text": "x", "output": "a.wav"})).await);
    assert!(relative.contains("full path"), "{relative}");
    let empty = failed(&call(&setup, "voice_say", json!({"text": "  "})).await);
    assert!(empty.contains("Give some text"), "{empty}");
}

#[tokio::test]
async fn transcribe_reads_a_wav_file() {
    let setup = setup(true).await;
    let clip = setup.tmp.path().join("speech.wav");
    write_clip(&clip, 1.0);
    let heard = data(
        &call(
            &setup,
            "voice_transcribe",
            json!({"path": clip.display().to_string()}),
        )
        .await,
    );
    assert_eq!(heard["text"], "the cat sat on the mat");
    assert!((heard["audio_seconds"].as_f64().unwrap() - 1.0).abs() < 0.05);
}

#[tokio::test]
async fn record_keeps_a_wav_and_can_transcribe_it() {
    let setup = setup(true).await;
    let out = setup.tmp.path().join("mic.wav");
    let args = json!({"seconds": 2, "output": out.display().to_string(), "transcribe": true});
    let heard = data(&call(&setup, "voice_record", args).await);
    // The fake microphone ends after one second, so the recording does too.
    assert!((heard["audio_seconds"].as_f64().unwrap() - 1.0).abs() < 0.05);
    assert_eq!(heard["text"], "the cat sat on the mat");
    assert!(out.is_file());
    let refused = failed(&call(&setup, "voice_record", json!({"seconds": 0})).await);
    assert!(refused.contains("1 to 120"), "{refused}");
}

#[tokio::test]
async fn prepare_then_list_shows_the_new_voice() {
    let setup = setup(true).await;
    let clips = setup.tmp.path().join("clips");
    std::fs::create_dir_all(&clips).unwrap();
    write_clip(&clips.join("Narrator.wav"), 4.0);
    write_clip(&clips.join("short.wav"), 1.0);
    let prepared = data(
        &call(
            &setup,
            "voice_prepare",
            json!({"paths": [clips.display().to_string()]}),
        )
        .await,
    );
    let rows = prepared["outcomes"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["result"] == "prepared" && r["name"] == "Narrator")
    );
    assert!(rows.iter().any(|r| r["result"] == "skipped"));
    let listed = data(&call(&setup, "voice_list", json!({})).await);
    assert_eq!(listed["default_voice"], "alba");
    assert!(
        listed["prepared"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "Narrator")
    );
}

#[tokio::test]
async fn voice_tools_are_absent_when_voice_is_off() {
    let setup = setup(false).await;
    let tools = setup.client.list_all_tools().await.unwrap();
    assert!(!tools.iter().any(|t| t.name.starts_with("voice_")));
    let on = setup_tools(true).await;
    for name in slimllm_mcp::server::VOICE_TOOLS {
        assert!(on.contains(&(*name).to_string()), "{name} offered");
    }
}

async fn setup_tools(enabled: bool) -> Vec<String> {
    let setup = setup(enabled).await;
    setup
        .client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.into_owned())
        .collect()
}

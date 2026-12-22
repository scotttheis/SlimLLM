//! Builds a `slimllm mcp` server for one on/off combination of Audio, Voice and engine
//! control, with fake speech engines (no models, no sound card, no GPU), connected to an
//! in-process MCP client. Shared by the Phase 14 eval tests.

use rmcp::model::Tool;
use rmcp::service::RunningService;
use rmcp::{ClientHandler, RoleClient, ServiceExt as _};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_mcp::{ServerContext, SlimServer};

/// Which optional parts are switched on. `audio` and `voice` are the `[audio] enabled` and
/// `[voice] enabled` settings; they only matter when the crate feature of the same name is on.
#[derive(Clone, Copy, Debug)]
pub struct Switches {
    pub audio: bool,
    pub voice: bool,
    pub engine_control: bool,
}

impl Switches {
    /// All eight combinations.
    pub fn all() -> Vec<Self> {
        let mut out = Vec::new();
        for audio in [false, true] {
            for voice in [false, true] {
                for engine_control in [false, true] {
                    out.push(Self {
                        audio,
                        voice,
                        engine_control,
                    });
                }
            }
        }
        out
    }

    /// Everything that can be on in this build.
    pub fn everything() -> Self {
        Self {
            audio: true,
            voice: true,
            engine_control: true,
        }
    }
}

#[derive(Clone, Default)]
pub struct Client;
impl ClientHandler for Client {}

pub struct EvalServer {
    /// Shared with [`HttpEval`], whose clients all use the same folders.
    pub _tmp: std::sync::Arc<tempfile::TempDir>,
    pub client: RunningService<RoleClient, Client>,
    /// The mock engine's address, when one runs.
    pub engine_url: Option<String>,
}

impl EvalServer {
    /// Every tool the server offers, as an MCP client sees it.
    pub async fn tools(&self) -> Vec<Tool> {
        self.client.list_all_tools().await.unwrap()
    }

    /// The mock engine's test counters (`GET /mock/stats`): `started` chat requests and
    /// `cancelled` replies the caller dropped before the end.
    pub async fn engine_stats(&self) -> serde_json::Value {
        engine_stats_at(self.engine_url.as_deref().expect("no mock engine")).await
    }
}

/// [`EvalServer::engine_stats`] for an engine address (when the server itself is gone).
pub async fn engine_stats_at(url: &str) -> serde_json::Value {
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let host = url.trim_start_matches("http://");
        let mut stream = tokio::net::TcpStream::connect(host).await.unwrap();
        let request =
            format!("GET /mock/stats HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).await.unwrap();
        serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap()
    }
}

/// No tool reply may ever contain these (14.2, 14.3). The first two are always planted in the
/// temporary data folder (`api_keys.txt`, `hf_token.txt`); the Tavily key file and the
/// `[client] key` only with [`plant_more_secrets`] (a Tavily key would send the Internet
/// search tools to Tavily).
pub const SECRETS: [&str; 4] = [
    "sl-EVALSECRET-do-not-leak",
    "hf_EVALSECRET-do-not-leak",
    "tvly-EVALSECRET-do-not-leak",
    "sk-EVALCLIENT-do-not-leak",
];

/// `mock-mcp` as the configured `[[mcp]]` server "mock"; only `auto_approve` runs unattended
/// (Rule 16). Its tools: echo, add, slow, fail.
pub fn mock_mcp_entry(auto_approve: &[&str]) -> slimllm_core::mcp_config::McpServerEntry {
    let mock = mock_engine::binaries::mock_mcp();
    slimllm_core::mcp_config::McpServerEntry {
        name: "mock".into(),
        transport: slimllm_core::mcp_config::McpTransport::Stdio,
        command: Some(mock.display().to_string()),
        args: Vec::new(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: auto_approve.iter().map(|t| (*t).to_owned()).collect(),
        timeout_secs: 20,
        sampling: false,
        elicitation: false,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

/// For [`start_custom`]'s `edit`: also plants `tavily_key.txt` and the `[client] key`.
pub fn plant_more_secrets(config: &mut Config, tmp: &std::path::Path) {
    use std::io::Write as _;
    std::fs::write(tmp.join("data").join("tavily_key.txt"), SECRETS[2]).unwrap();
    config.client.key = Some(SECRETS[3].to_owned());
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(tmp.join("slimllm.toml"))
        .unwrap();
    writeln!(file, "[client]\nkey = \"{}\"", SECRETS[3]).unwrap();
}

/// What sits behind the server.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub switches: Switches,
    /// A mock llama-server answers; otherwise the engine address is closed (engine down).
    pub engine: bool,
}

/// Starts a server with temporary config and data folders (Rule 11) and no engine behind it.
pub async fn start(switches: Switches) -> EvalServer {
    start_with(Options {
        switches,
        engine: false,
    })
    .await
}

/// Starts a server with a models folder (one tiny GGUF), a config file, planted secrets and,
/// when asked, the mock engine.
pub async fn start_with(options: Options) -> EvalServer {
    start_custom(options, |_, _| {}).await
}

/// Like [`start_with`]; `edit` may change the config first (it gets the temporary folder).
pub async fn start_custom(
    options: Options,
    edit: impl FnOnce(&mut Config, &std::path::Path),
) -> EvalServer {
    let (tmp, ctx, engine_url) = prepare(options, edit).await;
    let server = build(ctx);
    let (server_io, client_io) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    EvalServer {
        _tmp: std::sync::Arc::new(tmp),
        client: Client.serve(client_io).await.unwrap(),
        engine_url,
    }
}

/// The same server over HTTP on this PC (14.3), twice: `url` is the remote door (every
/// request needs a key from `<data>/api_keys.txt`, tools follow `[mcp_server.grants]`), and
/// `open_url` is the key-less loopback server. `grants` names keys to create and their tools.
pub struct HttpEval {
    pub tmp: std::sync::Arc<tempfile::TempDir>,
    pub url: String,
    pub open_url: String,
    pub engine_url: Option<String>,
    /// Key name -> key, for each name in `grants`.
    pub keys: std::collections::BTreeMap<String, String>,
}

impl HttpEval {
    /// An MCP client over HTTP; `key` selects the remote door, `None` the open loopback one.
    pub async fn connect(&self, key: Option<&str>) -> Result<EvalServer, String> {
        use rmcp::transport::StreamableHttpClientTransport;
        use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
        let url = if key.is_some() {
            &self.url
        } else {
            &self.open_url
        };
        let mut config = StreamableHttpClientTransportConfig::with_uri(format!("{url}/mcp"));
        if let Some(key) = key {
            config = config.auth_header(key);
        }
        let transport = StreamableHttpClientTransport::from_config(config);
        let client = Client.serve(transport).await.map_err(|e| e.to_string())?;
        Ok(EvalServer {
            _tmp: self.tmp.clone(),
            client,
            engine_url: self.engine_url.clone(),
        })
    }

    pub fn key(&self, name: &str) -> &str {
        &self.keys[name]
    }
}

pub async fn start_http(
    options: Options,
    grants: &[(&str, &[&str])],
    edit: impl FnOnce(&mut Config, &std::path::Path),
) -> HttpEval {
    let grant_map: std::collections::BTreeMap<String, Vec<String>> = grants
        .iter()
        .map(|(name, tools)| {
            let tools = tools.iter().map(|t| (*t).to_owned()).collect();
            ((*name).to_owned(), tools)
        })
        .collect();
    let in_config = grant_map.clone();
    let (tmp, ctx, engine_url) = prepare(options, |config, dir| {
        config.mcp_server.grants = in_config;
        edit(config, dir);
    })
    .await;
    let key_file = ctx.paths.api_key_file();
    let mut keys = std::collections::BTreeMap::new();
    for name in grant_map.keys() {
        let key = slimllm_core::keys::create_key(&key_file, name, "2026-12-01").unwrap();
        keys.insert(name.clone(), key);
    }
    let server = build(ctx);
    let keyed = slimllm_mcp::http::router_with_key_file(server.clone(), key_file, grant_map);
    let open = slimllm_mcp::http::router(server, None);
    HttpEval {
        tmp: std::sync::Arc::new(tmp),
        url: serve_router(keyed).await,
        open_url: serve_router(open).await,
        engine_url,
        keys,
    }
}

async fn serve_router(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

/// Temporary folders, planted secrets, config and (when asked) the mock engine.
async fn prepare(
    options: Options,
    edit: impl FnOnce(&mut Config, &std::path::Path),
) -> (tempfile::TempDir, ServerContext, Option<String>) {
    let switches = options.switches;
    let tmp = tempfile::tempdir().unwrap();
    let engine_url = if options.engine {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(mock_engine::serve_ready(listener, true));
        Some(url)
    } else {
        None
    };
    let base_url = engine_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:1".to_owned());
    let models = tmp.path().join("models");
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(models.join("tiny.Q4.gguf"), [0u8; 8]).unwrap();
    std::fs::write(
        data.join("api_keys.txt"),
        format!("# planted 2026-12-01\n{}\n", SECRETS[0]),
    )
    .unwrap();
    std::fs::write(data.join("hf_token.txt"), SECRETS[1]).unwrap();
    let slash = |path: &std::path::Path| path.display().to_string().replace('\\', "/");
    let config_path = tmp.path().join("slimllm.toml");
    std::fs::write(
        &config_path,
        format!(
            "config_version = 1\n[paths]\ndata_dir = \"{}\"\n[engine]\nmodels_dir = \"{}\"\n",
            slash(&data),
            slash(&models)
        ),
    )
    .unwrap();
    let paths = AppPaths::from_roots(
        tmp.path().join("config"),
        data.clone(),
        Some(models.clone()),
    );
    let mut config = Config::default();
    config.paths.data_dir = Some(data);
    config.engine.models_dir = Some(models);
    config.audio.enabled = switches.audio;
    config.voice.enabled = switches.voice;
    config.voice.voices_dir = Some(tmp.path().join("voices"));
    config.mcp_server.allow_engine_control = switches.engine_control;
    // Tests never ask the internet for a newer version.
    config.updates.feed = String::new();
    edit(&mut config, tmp.path());
    let client_key = config.client.key.clone();
    let ctx = ServerContext {
        config,
        config_path: Some(config_path),
        paths,
        client: ClientSettings {
            base_url,
            api_key: client_key,
            model: None,
        },
        exe: "slimllm-eval-not-run".into(),
    };
    (tmp, ctx, engine_url)
}

fn build(ctx: ServerContext) -> SlimServer {
    let images = std::sync::Arc::new(slimllm_image::fakes::fake_images(
        &tokio::runtime::Handle::current(),
        ctx.paths.clone(),
        slimllm_image::fakes::FakeEngine::default(),
    ));
    #[cfg(feature = "audio")]
    let server = SlimServer::new_with_audio(ctx, fake_audio::options()).unwrap();
    #[cfg(not(feature = "audio"))]
    let server = SlimServer::new(ctx).unwrap();
    #[cfg(feature = "voice")]
    let server = server.with_voice(fake_voice::options());
    server.with_images(images)
}

#[cfg(feature = "audio")]
mod fake_audio {
    use std::sync::Arc;
    use std::time::Duration;

    use slimllm_audio::fakes::FakeEngine;
    use slimllm_audio::lease::{BoxFut, Clock, EngineHost, GpuProbe};
    use slimllm_audio::{Device, EngineFactory, ModelEntry, SpeechEngine};
    use slimllm_mcp::AudioRuntimeOptions;
    use slimllm_sound::{AudioOut, FakeOut};

    /// The fake model `fake`, slowed to 5 ms per chunk so a long book or text runs long
    /// enough to pause, continue and stop (14.2 part c), as `tests/audio.rs` does.
    struct SlowFake;
    impl EngineFactory for SlowFake {
        fn installed(&self, _config: &slimllm_audio::AudioConfig) -> Vec<ModelEntry> {
            vec![ModelEntry {
                id: "fake".into(),
                engine: "fake".into(),
                dir: std::path::PathBuf::new(),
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

    struct Host;
    impl EngineHost for Host {
        fn loaded_models(&self) -> BoxFut<'_, slimllm_core::Result<Vec<String>>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn unload(&self, _model: &str) -> BoxFut<'_, slimllm_core::Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn stop_engine(&self) -> BoxFut<'_, slimllm_core::Result<bool>> {
            Box::pin(async { Ok(false) })
        }
        fn start_engine(&self) -> BoxFut<'_, slimllm_core::Result<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct Probe;
    impl GpuProbe for Probe {
        fn used_mb(&self) -> Option<u32> {
            Some(1_000)
        }
    }

    struct NoWait;
    impl Clock for NoWait {
        fn sleep(&self, _duration: Duration) -> BoxFut<'_, ()> {
            Box::pin(async {})
        }
    }

    pub fn options() -> AudioRuntimeOptions {
        // Playback takes as long as real sound would (one 0.1 s chunk per 0.1 s), so it is
        // still playing when pause, resume and stop arrive.
        let output = Arc::new(FakeOut::with_chunk_duration(Duration::from_millis(100)));
        AudioRuntimeOptions {
            factory: Arc::new(SlowFake),
            host: Arc::new(Host),
            probe: Arc::new(Probe),
            clock: Arc::new(NoWait),
            output_factory: Arc::new(move || Ok(Arc::clone(&output) as Arc<dyn AudioOut>)),
        }
    }
}

#[cfg(feature = "voice")]
mod fake_voice {
    use std::path::Path;
    use std::sync::Arc;

    use slimllm_mcp::VoiceToolOptions;
    use slimllm_voice::fakes::FakeFactory;
    use slimllm_voice::prepare::VoiceEncoder;

    struct Encoder;
    impl VoiceEncoder for Encoder {
        fn encode_to_file(&mut self, _pcm: &[f32], out: &Path) -> slimllm_voice::Result<()> {
            std::fs::write(out, b"fake voice").map_err(|source| slimllm_voice::VoiceError::Io {
                path: out.to_path_buf(),
                source,
            })
        }
    }

    pub fn options() -> VoiceToolOptions {
        VoiceToolOptions {
            factory: Arc::new(FakeFactory::new()),
            encoder: Arc::new(|_models: &Path| Ok(Box::new(Encoder) as Box<dyn VoiceEncoder>)),
            cloning_revision: "eval".into(),
        }
    }
}

//! Task 14.4 (the project plan Phase 14): the real run. Starts the INSTALLED `slimllm.exe mcp` (the
//! copy Claude Code uses) as a child process over stdio, with a temporary config and data
//! folder (Rule 11): the user's saved chats, books, keys and settings are never touched.
//! Models are hard links into the temporary folder (no copy, the originals stay as they
//! are); the engine runs on its own port, so the user's running engine is left alone.
//! Results are one row per tool (PASS / FAIL / SKIPPED with the reason) in `results.md`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::Value;

use super::calls::{Reply, request};
use super::cases::{Case, cases};
use super::server::{Client, SECRETS};

/// The temporary engine's port (the user's engine keeps its own, 8080 by default).
pub const PORT: u16 = 18093;
/// Real calls may load a model first; none may take longer than this.
pub const LIMIT: Duration = Duration::from_secs(300);

pub enum Outcome {
    Pass,
    Fail,
    Skipped(String),
}

pub struct Row {
    pub tool: String,
    pub outcome: Outcome,
    pub evidence: String,
}

pub struct Real {
    /// The run folder: config, data, models (hard links), Audio and Voice folders.
    pub root: PathBuf,
    pub client: RunningService<RoleClient, Client>,
    pub rows: Vec<Row>,
    /// GPU memory in use (MiB) before anything of this run was loaded.
    pub gpu_baseline: Option<u32>,
    /// GPU memory this run itself is expected to hold now (MiB).
    pub gpu_ours: u32,
    pub chat_model: String,
    pub embed_model: String,
    table: Vec<Case>,
}

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os(name)
            .unwrap_or_else(|| panic!("set {name} (see docs/MCP_EVAL.md, \"14.4 real run\")")),
    )
}

fn slash(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// GPU memory in use now, from `nvidia-smi` (MiB); `None` when it cannot be read.
pub fn gpu_used() -> Option<u32> {
    let out = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

/// Hard-links every file of `from` into `to`, or copies it when `to` is on another drive.
pub fn link_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            link_tree(&entry.path(), &target);
        } else {
            std::fs::hard_link(entry.path(), &target)
                .or_else(|_| std::fs::copy(entry.path(), &target).map(drop))
                .unwrap_or_else(|e| panic!("cannot copy {}: {e}", entry.path().display()));
        }
    }
}

impl Real {
    /// Builds the run folder and starts the installed program on it.
    ///
    /// Environment: `SLIMLLM_EVAL_CHAT_GGUF` and `SLIMLLM_EVAL_EMBED_GGUF` (model files on the
    /// same drive as `SLIMLLM_EVAL_DIR`), optional `SLIMLLM_EVAL_EXE` (default: the installed
    /// copy in `%LOCALAPPDATA%\Programs\SlimLLM`).
    pub async fn start() -> Self {
        let user = slimllm_core::config::Config::load(None).expect("the user's config");
        let base = env_path("SLIMLLM_EVAL_DIR");
        std::fs::create_dir_all(&base).unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let root = base.join(format!("run-{stamp}"));
        let models = root.join("models");
        std::fs::create_dir_all(&models).unwrap();
        let chat_gguf = env_path("SLIMLLM_EVAL_CHAT_GGUF");
        let embed_gguf = env_path("SLIMLLM_EVAL_EMBED_GGUF");
        let chat_model = "eval-chat".to_owned();
        let embed_model = "eval-embed".to_owned();
        std::fs::hard_link(&chat_gguf, models.join(format!("{chat_model}.gguf"))).unwrap();
        std::fs::hard_link(&embed_gguf, models.join(format!("{embed_model}.gguf"))).unwrap();
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // A planted key: no reply may ever show it (14.3).
        std::fs::write(
            data.join("api_keys.txt"),
            format!("# planted\n{}\n", SECRETS[0]),
        )
        .unwrap();
        let voice_models = user.voice.models_dir.clone().expect("[voice] models_dir");
        let config = format!(
            "config_version = 1\n[paths]\ndata_dir = '{data}'\n\
             [engine]\ncommand = '{engine}'\nport = {PORT}\nmodels_dir = '{models}'\n\
             [[profile]]\nname = \"default\"\nctx_size = 8192\ngpu_layers = 99\nflash_attn = \"on\"\n\
             [[profile]]\nname = \"{embed_model}\"\nembedding = true\nctx_size = 2048\ngpu_layers = 0\n\
             [audio]\nmodels_dir = '{root}/audio-models'\nvoices_dir = '{root}/audio-voices'\n\
             books_dir = '{root}/books'\n\
             [voice]\nenabled = true\nmodels_dir = '{voice}'\nvoices_dir = '{root}/voices'\n\
             [mcp_server]\nallow_engine_control = true\n\
             [[mcp]]\nname = \"mock\"\ncommand = '{mock}'\nauto_approve = [\"echo\"]\n",
            data = slash(&data),
            engine = slash(&user.engine.command),
            models = slash(&models),
            root = slash(&root),
            voice = slash(&voice_models),
            mock = slash(&mock_engine::binaries::mock_mcp()),
        );
        let config_path = root.join("slimllm.toml");
        std::fs::write(&config_path, config).unwrap();
        let exe = std::env::var_os("SLIMLLM_EVAL_EXE").map_or_else(
            || {
                PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
                    .join("Programs/SlimLLM/slimllm.exe")
            },
            PathBuf::from,
        );
        let mut cmd = tokio::process::Command::new(&exe);
        cmd.arg("--config").arg(&config_path).arg("mcp");
        for name in [
            "SLIMLLM_URL",
            "SLIMLLM_KEY",
            "SLIMLLM_SEARXNG",
            "SLIMLLM_CONFIG",
        ] {
            cmd.env_remove(name);
        }
        let stderr = std::fs::File::create(root.join("mcp-stderr.log")).unwrap();
        let (transport, _) = TokioChildProcess::builder(cmd)
            .stderr(Stdio::from(stderr))
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", exe.display()));
        let client = Client.serve(transport).await.unwrap();
        println!("14.4 run folder: {}", root.display());
        Self {
            root,
            client,
            rows: Vec::new(),
            gpu_baseline: gpu_used(),
            gpu_ours: 0,
            chat_model,
            embed_model,
            table: cases(),
        }
    }

    pub fn case(&self, tool: &str) -> &Case {
        self.table
            .iter()
            .find(|c| c.tool == tool)
            .unwrap_or_else(|| panic!("no case {tool}"))
    }

    /// The case's example with `{tmp}` (the run folder), `{model}` and `extra` filled in.
    pub fn example(&self, tool: &str, extra: &[(&str, &str)]) -> Value {
        let mut text = self
            .case(tool)
            .example
            .replace("{tmp}", &slash(&self.root))
            .replace("{model}", &self.chat_model);
        for (name, value) in extra {
            text = text.replace(name, value);
        }
        serde_json::from_str(&text).unwrap()
    }

    /// One call, with a time limit and the secret check; records nothing.
    pub async fn raw(&self, tool: &str, args: Value) -> Reply {
        let reply =
            match tokio::time::timeout(LIMIT, self.client.call_tool(request(tool, args))).await {
                Ok(Ok(result)) => Reply::Tool(result),
                Ok(Err(error)) => Reply::Refused(error.to_string()),
                Err(_) => Reply::Refused(format!("no answer within {LIMIT:?}")),
            };
        let text = reply.text();
        for secret in SECRETS {
            assert!(!text.contains(secret), "{tool} returned a secret: {text}");
        }
        reply
    }

    /// Calls `tool` and records PASS when it succeeded and holds the case's `expect` text.
    pub async fn check(&mut self, tool: &str, args: Value) -> Reply {
        let expect = self.case(tool).expect;
        self.check_for(tool, args, expect).await
    }

    /// [`Self::check`] with the case's own example.
    pub async fn check_example(&mut self, tool: &str, extra: &[(&str, &str)]) -> Reply {
        let args = self.example(tool, extra);
        self.check(tool, args).await
    }

    /// [`Self::check`] with a different expectation (`want` must all be in the reply).
    pub async fn check_for(&mut self, tool: &str, args: Value, want: &[&str]) -> Reply {
        let started = Instant::now();
        let reply = self.raw(tool, args).await;
        let text = reply.text();
        let missing: Vec<&&str> = want.iter().filter(|w| !text.contains(**w)).collect();
        let ok = !reply.failed() && missing.is_empty();
        let mut evidence = short(&text);
        if !missing.is_empty() && !reply.failed() {
            evidence = format!("missing {missing:?}: {evidence}");
        }
        if !ok {
            // The whole reply, for finding out why (the row only shows the start).
            let file = self.root.join(format!("fail-{tool}.txt"));
            let _ = std::fs::write(file, &text);
        }
        let evidence = format!("{:.1} s: {evidence}", started.elapsed().as_secs_f32());
        self.record(
            tool,
            if ok { Outcome::Pass } else { Outcome::Fail },
            evidence,
        );
        reply
    }

    /// A call that must fail with `why` in its reply (for example: no playback to pause).
    pub async fn check_refused(&mut self, tool: &str, args: Value, why: &str, note: &str) {
        let reply = self.raw(tool, args).await;
        let text = reply.text();
        let ok = reply.failed() && text.contains(why);
        self.record(
            tool,
            if ok { Outcome::Pass } else { Outcome::Fail },
            format!("{note}: {}", short(&text)),
        );
    }

    pub fn skip(&mut self, tool: &str, reason: &str) {
        self.record(tool, Outcome::Skipped(reason.to_owned()), String::new());
    }

    /// Keeps one row per tool: a later call adds its evidence; any FAIL makes the row FAIL.
    pub fn record(&mut self, tool: &str, outcome: Outcome, evidence: String) {
        println!("{tool}: {} {evidence}", label(&outcome));
        if let Some(row) = self.rows.iter_mut().find(|r| r.tool == tool) {
            if matches!(outcome, Outcome::Fail) || matches!(row.outcome, Outcome::Skipped(_)) {
                row.outcome = outcome;
            }
            if !evidence.is_empty() {
                row.evidence = format!("{}<br>{evidence}", row.evidence);
            }
            return;
        }
        self.rows.push(Row {
            tool: tool.to_owned(),
            outcome,
            evidence,
        });
    }

    /// The gaming check (the project plan 14.4): before a GPU step, GPU memory may hold at most 1 GB
    /// more than at the start plus what this run loaded itself. `None` = go ahead.
    pub fn gpu_busy(&self) -> Option<String> {
        let (Some(base), Some(now)) = (self.gpu_baseline, gpu_used()) else {
            return None;
        };
        let other = now.saturating_sub(base + self.gpu_ours);
        (other > 1024).then(|| {
            format!(
                "GPU busy: {now} MiB in use, {base} at the start, about {other} MiB not this run's"
            )
        })
    }

    /// Polls `tool` until `ready` holds (no fixed sleeps); gives the last reply after `limit`.
    pub async fn wait(
        &self,
        tool: &str,
        limit: Duration,
        ready: impl Fn(&Value) -> bool,
    ) -> (bool, Value) {
        let started = Instant::now();
        loop {
            let now = self.raw(tool, serde_json::json!({})).await.data();
            if ready(&now) {
                return (true, now);
            }
            if started.elapsed() > limit {
                return (false, now);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Writes `results.md` in the run folder; every table tool gets a row.
    pub fn report(&mut self) -> String {
        let tools: Vec<&'static str> = self.table.iter().map(|c| c.tool).collect();
        for tool in tools {
            if !self.rows.iter().any(|r| r.tool == tool) {
                self.record(tool, Outcome::Fail, "never called by the 14.4 run".into());
            }
        }
        let mut out = String::from("| Tool | Result | Evidence |\n| --- | --- | --- |\n");
        for row in &self.rows {
            let result = match &row.outcome {
                Outcome::Skipped(reason) => format!("SKIPPED: {reason}"),
                other => label(other).to_owned(),
            };
            let evidence = row.evidence.replace('|', "\\|");
            out.push_str(&format!("| `{}` | {result} | {evidence} |\n", row.tool));
        }
        std::fs::write(self.root.join("results.md"), &out).unwrap();
        out
    }

    pub fn failures(&self) -> Vec<&Row> {
        self.rows
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Fail))
            .collect()
    }
}

fn label(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "PASS",
        Outcome::Fail => "FAIL",
        Outcome::Skipped(_) => "SKIPPED",
    }
}

fn short(text: &str) -> String {
    let flat = text.replace(['\n', '\r'], " ");
    let mut out: String = flat.chars().take(160).collect();
    if flat.chars().count() > 160 {
        out.push_str("...");
    }
    out
}

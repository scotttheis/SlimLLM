//! Turns [`Config`] into llama-server router arguments and the presets INI.
//!
//! Facts used here were measured in task 2.3 (`docs/ENVIRONMENT.md`, "Router mode"):
//! command-line arguments override preset values, so per-model settings (context size,
//! GPU layers, threads) go only into the presets INI, never onto the command line.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use crate::config::{Config, DEFAULT_PROFILE_NAME, ProfileConfig};
use crate::engine::models::{gguf_stem, scan_models_dir};
use crate::engine::nested_models;
use crate::models::places::Places;
use crate::paths::{AppPaths, ensure_dir};
use crate::{Error, Result};

/// Everything needed to start llama-server: the program, its arguments as a list (never a
/// shell string), and the presets INI that must be written to `presets_path` first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub presets_path: PathBuf,
    pub presets_ini: String,
}

/// Counts keys in an `--api-key-file` text: non-empty lines that are not `#` comments.
pub fn count_api_keys(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .count()
}

/// First key in the key file, for SlimLLM's own requests to the router; `None` if there is
/// no file or no key (the router then accepts requests without a key).
pub fn first_api_key(paths: &AppPaths) -> Option<String> {
    let text = fs::read_to_string(paths.api_key_file()).ok()?;
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
}

/// Every key in the key file (none if there is no file), for checks SlimLLM does itself,
/// such as `slimllm mcp --http` on a non-loopback address.
pub fn api_keys(paths: &AppPaths) -> Vec<String> {
    fs::read_to_string(paths.api_key_file())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// Reads the key file (if any), writes the presets INI and returns the launch spec.
pub fn prepare_launch(config: &Config, paths: &AppPaths) -> Result<LaunchSpec> {
    let key_file = paths.api_key_file();
    let key_count = match fs::read_to_string(&key_file) {
        Ok(text) => count_api_keys(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => {
            return Err(Error::Message(format!(
                "cannot read API key file '{}': {error}",
                key_file.display()
            )));
        }
    };
    let mut spec = build_launch(config, paths, key_count)?;
    let places = Places::load(paths.data_dir());
    spec.presets_ini = with_found_models(
        std::mem::take(&mut spec.presets_ini),
        &config.profiles,
        paths.models_dir(),
        &places,
    );
    ensure_dir(paths.data_dir())?;
    fs::write(&spec.presets_path, &spec.presets_ini).map_err(|error| {
        Error::Message(format!(
            "cannot write presets file '{}': {error}",
            spec.presets_path.display()
        ))
    })?;
    Ok(spec)
}

/// Pure part of [`prepare_launch`]: `api_key_count` is the number of keys in
/// [`AppPaths::api_key_file`]. Refuses a non-loopback host unless `allow_remote` is set and
/// at least one key exists.
pub fn build_launch(config: &Config, paths: &AppPaths, api_key_count: usize) -> Result<LaunchSpec> {
    let engine = &config.engine;
    let key_file = paths.api_key_file();
    check_extra_args(&engine.extra_args)?;
    if !is_loopback_host(&engine.host) {
        if !engine.allow_remote {
            return Err(Error::Message(format!(
                "engine.host = \"{}\" is not a loopback address, so other computers could reach \
                 the engine. Set allow_remote = true in [engine] and create an API key with \
                 `slimllm token create`, or use host = \"127.0.0.1\"",
                engine.host
            )));
        }
        if api_key_count == 0 {
            return Err(Error::Message(format!(
                "remote access (engine.host = \"{}\") needs at least one API key in '{}'; \
                 create one with `slimllm token create`",
                engine.host,
                key_file.display()
            )));
        }
    }

    let presets_path = paths.presets_file();
    let mut args: Vec<OsString> = Vec::new();
    let mut push = |flag: &str, value: OsString| {
        args.push(flag.into());
        args.push(value);
    };
    push("--models-dir", paths.models_dir().into());
    push("--models-preset", presets_path.clone().into());
    push("--models-max", engine.models_max.to_string().into());
    push("--host", engine.host.clone().into());
    push("--port", engine.port.to_string().into());
    if engine.memory_margin_mib > 0 {
        push(
            "--models-memory-margin",
            engine.memory_margin_mib.to_string().into(),
        );
    }
    if engine.idle_sleep_secs > 0 {
        push(
            "--sleep-idle-seconds",
            engine.idle_sleep_secs.to_string().into(),
        );
    }
    // An empty key file is not passed: it would protect nothing and only confuse.
    if api_key_count > 0 {
        push("--api-key-file", key_file.into());
    }
    args.push("--no-webui".into());
    args.extend(engine.extra_args.iter().map(OsString::from));

    Ok(LaunchSpec {
        program: crate::setup::engine_program(&engine.command, paths, crate::setup::parts()),
        args,
        presets_ini: with_nested_models(
            render_presets(&config.profiles, paths.models_dir())?,
            &config.profiles,
            paths.models_dir(),
        ),
        presets_path,
    })
}

/// Flags SlimLLM sets itself (or must never be set). Later arguments win in llama-server, so
/// one of these in `extra_args` would bypass the remote-access check (`--host`), turn the
/// web UI back on (`--ui`/`--webui`, Rule 2), point readiness checks at the wrong port, or
/// leave router mode (`-m`/`--model`). Spellings from `llama-server --help` (b12069).
const MANAGED_FLAGS: &[&str] = &[
    "--host",
    "--port",
    "--api-key-file",
    "--models-dir",
    "--models-preset",
    "--ui",
    "--webui",
    "-m",
    "--model",
];

fn check_extra_args(extra_args: &[String]) -> Result<()> {
    for arg in extra_args {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
        if MANAGED_FLAGS.contains(&flag) {
            return Err(Error::Message(format!(
                "engine.extra_args must not contain '{flag}': SlimLLM sets it from the config \
                 (see [engine] host, port, models_dir and the API key file); remove it"
            )));
        }
    }
    Ok(())
}

/// Adds one section per model found in subfolders (see [`nested_models`]), so a whole
/// folder tree can be used as the models folder.
fn with_nested_models(mut ini: String, profiles: &[ProfileConfig], models_dir: &Path) -> String {
    for model in nested_models(models_dir) {
        let taken = profiles.iter().any(|p| p.name.trim() == model.id);
        let Some(path) = model.path.to_str() else {
            continue;
        };
        if taken || model.id.contains(['[', ']', '=', '\n', '\r']) || path.contains(['\n', '\r']) {
            continue;
        }
        let _ = write!(ini, "\n[{}]\nmodel = {path}\n", model.id);
    }
    ini
}

/// Adds one section per registered Chat model that lives outside the models folder (found in
/// LM Studio and the like): the section is the plain file stem and `model` the absolute path.
fn with_found_models(
    mut ini: String,
    profiles: &[ProfileConfig],
    models_dir: &Path,
    places: &Places,
) -> String {
    let mut taken_ids: Vec<String> = profiles.iter().map(|p| p.name.trim().to_owned()).collect();
    if let Ok(own) = scan_models_dir(models_dir) {
        taken_ids.extend(own.into_iter().map(|m| m.id));
    }
    taken_ids.extend(nested_models(models_dir).into_iter().map(|m| m.id));
    for file in places.chat_files() {
        let Some(stem) = file
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(gguf_stem)
        else {
            continue;
        };
        let Some(path) = file.to_str() else {
            continue;
        };
        if taken_ids.iter().any(|id| id == stem)
            || stem.contains(['[', ']', '=', '\n', '\r'])
            || path.contains(['\n', '\r'])
        {
            continue;
        }
        let _ = write!(ini, "\n[{stem}]\nmodel = {path}\n");
        taken_ids.push(stem.to_owned());
    }
    ini
}

/// Renders `[[profile]]` entries as a llama-server presets INI (`version = 1`).
pub fn render_presets(profiles: &[ProfileConfig], models_dir: &Path) -> Result<String> {
    let mut ini = String::from(
        "; Generated by SlimLLM from its config file; edits here are overwritten on every start.\n\
         version = 1\n",
    );
    for profile in profiles {
        let section = if profile.name == DEFAULT_PROFILE_NAME && profile.model.is_none() {
            "*"
        } else {
            profile.name.trim()
        };
        let _ = write!(ini, "\n[{section}]\n");
        if let Some(model) = &profile.model {
            // llama-server resolves relative preset paths against its working directory,
            // so a bare file name is anchored to models_dir here.
            let path = models_dir.join(model);
            let path = path.to_str().ok_or_else(|| {
                Error::Message(format!(
                    "profile '{}': model path '{}' is not valid UTF-8",
                    profile.name,
                    path.display()
                ))
            })?;
            if path.contains(['\n', '\r']) {
                return Err(Error::Message(format!(
                    "profile '{}': model path must not contain line breaks",
                    profile.name
                )));
            }
            let _ = writeln!(ini, "model = {path}");
        }
        for (key, value) in [
            ("ctx-size", profile.ctx_size),
            ("n-gpu-layers", profile.gpu_layers),
            ("threads", profile.threads),
        ] {
            if let Some(value) = value {
                let _ = writeln!(ini, "{key} = {value}");
            }
        }
        if let Some(kind) = &profile.cache_type {
            check_choice(&profile.name, "cache_type", kind, &["f16", "q8_0", "q4_0"])?;
            let _ = writeln!(
                ini,
                "cache-type-k = {kind}
cache-type-v = {kind}"
            );
        }
        if let Some(mode) = &profile.flash_attn {
            check_choice(&profile.name, "flash_attn", mode, &["on", "off", "auto"])?;
            let _ = writeln!(ini, "flash-attn = {mode}");
        }
        if profile.embedding == Some(true) {
            let _ = writeln!(ini, "embedding = true");
        }
        if let Some(budget) = profile.reasoning_budget {
            if budget < -1 {
                return Err(Error::Message(format!(
                    "profile '{}': reasoning_budget must be -1 (no limit), 0 or more, not {budget}",
                    profile.name
                )));
            }
            let _ = writeln!(ini, "reasoning-budget = {budget}");
            if budget > 0 {
                // Without it the model is cut off mid-thought; this lets it wrap up and answer.
                let _ = writeln!(
                    ini,
                    "reasoning-budget-message = Okay, I have thought enough. Time to answer."
                );
            }
        }
    }
    Ok(ini)
}

fn check_choice(profile: &str, key: &str, value: &str, allowed: &[&str]) -> Result<()> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(Error::Message(format!(
        "profile '{profile}': {key} must be one of {}, not '{value}'",
        allowed.join(", ")
    )))
}

/// True when every address in `host` (llama-server accepts a comma-separated list) stays on
/// this computer: loopback IPs, `localhost`, or UNIX socket paths ending in `.sock`.
pub fn is_loopback_host(host: &str) -> bool {
    let mut parts = host.split(',').map(str::trim).peekable();
    parts.peek().is_some()
        && parts.all(|part| {
            let bare = part.trim_start_matches('[').trim_end_matches(']');
            part.eq_ignore_ascii_case("localhost")
                || part.ends_with(".sock")
                || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
        })
}

#[cfg(test)]
#[path = "args_tests.rs"]
mod tests;

//! Where a client (`slimllm tui`, `slimllm chat`, later MCP) sends its requests and with
//! which key. Clients talk to llama-server directly (the project plan 1.3.3).

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::engine::{first_api_key, local_base_url};
use crate::paths::AppPaths;
use crate::{Error, Result};

/// Environment variable overriding `[client] url`.
pub const URL_ENV: &str = "SLIMLLM_URL";
/// Environment variable overriding `[client] key`.
pub const KEY_ENV: &str = "SLIMLLM_KEY";

/// `[client]` config section. Every value is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClientConfig {
    /// Server to talk to, e.g. `http://192.168.0.10:8080`. Default: this computer's engine.
    pub url: Option<String>,
    /// API key for that server. Prefer the `SLIMLLM_KEY` variable over writing it here.
    pub key: Option<String>,
    /// Model id chosen when a chat starts (`slimllm models` shows the ids).
    pub model: Option<String>,
    /// Most tool-call rounds per question when MCP tools are on (default 8).
    pub max_tool_rounds: Option<usize>,
    /// Largest MCP resource the TUI attaches to a message, in KiB (default 256).
    pub max_resource_kib: Option<u64>,
    /// SearXNG server the Internet search tries first, e.g. `http://192.168.0.20:8888`
    /// (its JSON output must be switched on). `SLIMLLM_SEARXNG` takes priority.
    pub searxng_url: Option<String>,
    /// `false` keeps Internet search away from the free Exa and Firecrawl services, e.g. to
    /// use only your own SearXNG server. Default: true.
    pub free_search: Option<bool>,
    /// Folder the full-access CLI starts in; its AGENTS.md is read first. Default: your
    /// home folder.
    pub work_dir: Option<std::path::PathBuf>,
}

/// Environment variable overriding `[client] searxng_url`.
pub const SEARXNG_ENV: &str = "SLIMLLM_SEARXNG";

impl ClientConfig {
    /// `work_dir`, else the home folder, else the current one.
    #[must_use]
    pub fn work_dir(&self) -> std::path::PathBuf {
        self.work_dir.clone().unwrap_or_else(|| {
            directories::BaseDirs::new()
                .map_or_else(|| ".".into(), |base| base.home_dir().to_path_buf())
        })
    }

    /// The SearXNG address: `SLIMLLM_SEARXNG`, else `searxng_url`; blank counts as unset.
    #[must_use]
    pub fn searxng(&self) -> Option<String> {
        std::env::var(SEARXNG_ENV)
            .ok()
            .or_else(|| self.searxng_url.clone())
            .map(|url| url.trim().trim_end_matches('/').to_owned())
            .filter(|url| !url.is_empty())
    }
}

/// Values given on the command line or in the environment, highest priority first.
#[derive(Clone, Debug, Default)]
pub struct ClientOverrides {
    pub cli_url: Option<String>,
    pub cli_key: Option<String>,
    pub env_url: Option<String>,
    pub env_key: Option<String>,
}

impl ClientOverrides {
    /// Command-line values plus `SLIMLLM_URL` / `SLIMLLM_KEY`.
    #[must_use]
    pub fn from_env(cli_url: Option<String>, cli_key: Option<String>) -> Self {
        Self {
            cli_url,
            cli_key,
            env_url: std::env::var(URL_ENV).ok(),
            env_key: std::env::var(KEY_ENV).ok(),
        }
    }
}

/// The resolved connection settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientSettings {
    /// `http://host:port` without a trailing `/` or `/v1`.
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: Option<String>,
}

/// Picks URL and key: command line, then environment, then `[client]`, then the local
/// engine (`[engine] host/port`). The local key file is used only for that last case, so
/// a local key is never sent to a server the user named.
pub fn resolve_client(
    config: &Config,
    paths: &AppPaths,
    overrides: ClientOverrides,
) -> Result<ClientSettings> {
    let given_url = non_empty(overrides.cli_url)
        .or_else(|| non_empty(overrides.env_url))
        .or_else(|| non_empty(config.client.url.clone()));
    let given_key = non_empty(overrides.cli_key)
        .or_else(|| non_empty(overrides.env_key))
        .or_else(|| non_empty(config.client.key.clone()));
    let (base_url, api_key) = match given_url {
        Some(url) => (normalize_url(&url)?, given_key),
        None => (
            local_base_url(&config.engine.host, config.engine.port),
            given_key.or_else(|| first_api_key(paths)),
        ),
    };
    Ok(ClientSettings {
        base_url,
        api_key,
        model: non_empty(config.client.model.clone()),
    })
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Accepts `http://host:port`, with or without a trailing `/` or `/v1` (the form OpenAI
/// clients use). HTTPS is refused: SlimLLM's HTTP client is built without TLS (Section 8).
pub fn normalize_url(url: &str) -> Result<String> {
    let url = url.trim();
    if url.starts_with("https://") {
        return Err(Error::Message(format!(
            "'{url}': https is not supported; use http:// over a VPN (see docs/REMOTE.md)"
        )));
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return Err(Error::Message(format!(
            "'{url}' is not a server address; use the form http://host:port"
        )));
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest
        .strip_suffix("/v1")
        .unwrap_or(rest)
        .trim_end_matches('/');
    if rest.is_empty() {
        return Err(Error::Message(format!("'{url}' has no host name")));
    }
    Ok(format!("http://{rest}"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn paths_in(root: &Path) -> AppPaths {
        AppPaths::from_roots(root.join("cfg"), root.join("data"), None)
    }

    #[test]
    fn urls_are_normalized_and_bad_ones_refused() {
        for (input, want) in [
            ("http://a:1", "http://a:1"),
            ("http://a:1/", "http://a:1"),
            ("  http://a:1/v1/ ", "http://a:1"),
            ("http://[::1]:8080/v1", "http://[::1]:8080"),
        ] {
            assert_eq!(normalize_url(input).unwrap(), want, "{input}");
        }
        for bad in ["https://a:1", "a:1", "ftp://a", "http://", "http:///v1"] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn default_is_the_local_engine_with_the_local_key() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = paths_in(tmp.path());
        let mut config = Config::default();
        config.engine.host = "0.0.0.0".into();
        config.engine.port = 8094;

        let settings = resolve_client(&config, &paths, ClientOverrides::default()).unwrap();
        assert_eq!(settings.base_url, "http://127.0.0.1:8094");
        assert_eq!(settings.api_key, None);

        fs::create_dir_all(paths.data_dir()).unwrap();
        fs::write(paths.api_key_file(), "# pc 2026-11-09\nsl-local\n").unwrap();
        let settings = resolve_client(&config, &paths, ClientOverrides::default()).unwrap();
        assert_eq!(settings.api_key.as_deref(), Some("sl-local"));
    }

    #[test]
    fn priority_is_cli_then_env_then_config() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = paths_in(tmp.path());
        fs::create_dir_all(paths.data_dir()).unwrap();
        fs::write(paths.api_key_file(), "sl-local\n").unwrap();
        let mut config = Config {
            client: ClientConfig {
                url: Some("http://config:1".into()),
                key: Some("sl-config".into()),
                model: Some("chimera".into()),
                max_tool_rounds: None,
                max_resource_kib: None,
                searxng_url: None,
                free_search: None,
                work_dir: None,
            },
            ..Config::default()
        };

        let all = ClientOverrides {
            cli_url: Some("http://cli:1".into()),
            cli_key: Some("sl-cli".into()),
            env_url: Some("http://env:1".into()),
            env_key: Some("sl-env".into()),
        };
        let s = resolve_client(&config, &paths, all.clone()).unwrap();
        assert_eq!(
            (s.base_url.as_str(), s.api_key.as_deref()),
            ("http://cli:1", Some("sl-cli"))
        );
        assert_eq!(s.model.as_deref(), Some("chimera"));

        let env_only = ClientOverrides {
            cli_url: None,
            cli_key: Some(" ".into()),
            ..all
        };
        let s = resolve_client(&config, &paths, env_only).unwrap();
        assert_eq!(
            (s.base_url.as_str(), s.api_key.as_deref()),
            ("http://env:1", Some("sl-env"))
        );

        let s = resolve_client(&config, &paths, ClientOverrides::default()).unwrap();
        assert_eq!(
            (s.base_url.as_str(), s.api_key.as_deref()),
            ("http://config:1", Some("sl-config"))
        );

        // A named server never receives the local key.
        config.client.key = None;
        let s = resolve_client(&config, &paths, ClientOverrides::default()).unwrap();
        assert_eq!(s.api_key, None);
    }
}

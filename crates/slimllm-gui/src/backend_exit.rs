//! Closing the window frees the video memory: models loaded in this PC's engine are unloaded
//! (the user's request, the project plan Section 8, 2026-11-10/11).

use std::time::Duration;

use super::Backend;

/// How long closing the window waits for the router.
const UNLOAD_WAIT: Duration = Duration::from_secs(5);

/// The host part of `http://host:port/...`, for the loopback check.
fn host_of(base_url: &str) -> &str {
    let rest = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.strip_prefix('[') {
        // IPv6: `[::1]:8080`
        Some(v6) => v6.split(']').next().unwrap_or(v6),
        None => authority.split(':').next().unwrap_or(authority),
    }
}

/// Only an engine on this PC is touched; a server reached over the network is someone
/// else's and keeps its models.
pub(crate) fn is_local(base_url: &str) -> bool {
    let host = host_of(base_url);
    host.eq_ignore_ascii_case("localhost") || slimllm_core::engine::is_loopback_host(host)
}

impl Backend {
    /// Unloads every model the router reports as loaded or loading and waits for it (at
    /// most [`UNLOAD_WAIT`]). Returns the ids it asked to unload. Waits on a plain channel,
    /// not `block_on`, so it can be called from the window thread.
    pub fn unload_loaded(&self) -> Vec<String> {
        let router = self.router.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.rt.spawn(async move {
            let mut asked = Vec::new();
            match router.models().await {
                Ok(models) => {
                    for model in models {
                        if matches!(model.status.as_deref(), Some("loaded" | "loading")) {
                            if let Err(error) = router.unload(&model.id).await {
                                tracing::warn!("cannot unload '{}' on exit: {error}", model.id);
                            }
                            asked.push(model.id);
                        }
                    }
                }
                Err(error) => tracing::warn!("cannot list models on exit: {error}"),
            }
            let _ = tx.send(asked);
        });
        rx.recv_timeout(UNLOAD_WAIT).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::is_local;

    #[test]
    fn only_this_pc_counts_as_local() {
        for url in [
            "http://127.0.0.1:8080",
            "http://localhost:8080/v1",
            "http://[::1]:8080",
        ] {
            assert!(is_local(url), "{url}");
        }
        for url in [
            "http://192.168.1.5:8080",
            "http://gpu-box:8080",
            "https://example.org",
        ] {
            assert!(!is_local(url), "{url}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_unloads_what_is_loaded() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(mock_engine::serve_with(listener, true, Duration::ZERO));
        let settings = slimllm_core::client::ClientSettings {
            base_url: url,
            api_key: None,
            model: None,
        };
        let backend = crate::backend::Backend::new(
            tokio::runtime::Handle::current(),
            &settings,
            std::sync::Arc::new(|| {}),
            crate::backend::tests::memory_store(),
        )
        .unwrap();
        backend.router.load("mock-model-2").await.unwrap();
        let loaded = async {
            loop {
                let models = backend.router.models().await.unwrap();
                if models
                    .iter()
                    .any(|m| m.id == "mock-model-2" && m.status.as_deref() == Some("loaded"))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), loaded)
            .await
            .expect("the mock never reported the model as loaded");

        // The window thread is not a runtime thread; `block_in_place` stands in for it.
        let asked = tokio::task::block_in_place(|| backend.unload_loaded());
        assert!(asked.contains(&"mock-model-2".to_owned()), "{asked:?}");
        let models = backend.router.models().await.unwrap();
        assert!(
            models
                .iter()
                .all(|m| !matches!(m.status.as_deref(), Some("loaded" | "loading"))),
            "{models:?}"
        );
    }
}

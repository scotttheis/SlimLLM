//! The internet tools used by Send.

use std::sync::Arc;

use slimllm_mcp::web::WebTools;

use crate::backend::Backend;

impl Backend {
    /// The internet tools; `None` (logged) if the HTTP client cannot start. Search tries
    /// Exa, Firecrawl, SearXNG (if set), Tavily (if a key is set; re-read each message),
    /// DuckDuckGo, then Wikipedia.
    pub(super) fn web_tools(&mut self) -> Option<Arc<WebTools>> {
        let key = slimllm_mcp::web::tavily_key(self.search_key_file.as_deref());
        if self.web.is_none() || self.web_key != key {
            match WebTools::new() {
                Ok(mut web) => {
                    if self.free_search_off {
                        web = web.without_free_search();
                    }
                    if let Some(base) = &self.searxng_url {
                        web = web.with_searxng(base);
                    }
                    if let Some(key) = key.clone() {
                        web = web.with_tavily(key);
                    }
                    tracing::info!("internet search engines: {}", web.engines().join(", "));
                    self.web = Some(Arc::new(web));
                    self.web_key = key;
                }
                Err(error) => tracing::warn!("internet tools unavailable: {error}"),
            }
        }
        self.web.clone()
    }
}

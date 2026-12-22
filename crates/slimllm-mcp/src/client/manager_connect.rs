//! Connecting one server, watching it and reading its lists.

use rmcp::model::SubscriptionFilter;

use super::*;

/// One list request with a time limit: `None` when it did not answer in time (logged), an
/// empty list when it answered with an error ("method not found" = none).
pub(super) async fn bounded<T, E>(
    server: &str,
    what: &str,
    limit: Duration,
    list: impl Future<Output = Result<Vec<T>, E>>,
) -> Option<Vec<T>> {
    match tokio::time::timeout(limit, list).await {
        Ok(answer) => Some(answer.unwrap_or_default()),
        Err(_) => {
            tracing::warn!(%server, what, "MCP server did not answer its list in time");
            None
        }
    }
}

impl McpManager {
    /// Boxed so the restart in `watch` (which calls this again) has a known `Send` type.
    pub(super) fn connect(
        &self,
        slot: Arc<Slot>,
    ) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        let manager = self.clone();
        Box::pin(async move { manager.connect_inner(slot).await })
    }

    pub(super) async fn connect_inner(&self, slot: Arc<Slot>) {
        let entry = &slot.entry;
        let log_path = self.inner.logs_dir.join(format!("mcp-{}.log", entry.name));
        let handler = Handler {
            server: entry.name.clone(),
            events: self.inner.events.clone(),
            refresh: self.inner.refresh.clone(),
            log_path: log_path.clone(),
            entry: Arc::new(entry.clone()),
            hooks: self.inner.hooks.clone(),
        };
        let limit = Duration::from_secs(entry.timeout_secs);
        let started =
            match tokio::time::timeout(limit, start_service(entry, handler, &log_path)).await {
                Err(_) => Err(format!("did not start within {} s", entry.timeout_secs)),
                Ok(result) => result,
            };
        let service = match started {
            Ok(service) => service,
            Err(error) => {
                // A stdio server's own output (often the real reason) is in its log file.
                let error = match entry.transport {
                    McpTransport::Stdio => format!("{error} (its output: {})", log_path.display()),
                    McpTransport::Http => error,
                };
                tracing::warn!(server = %entry.name, %error, "MCP server failed to start");
                slot.state.write().await.view.status = ServerStatus::Failed(error);
                return;
            }
        };
        let version = service
            .peer()
            .peer_info()
            .map(|i| i.protocol_version.clone());
        let modern = version
            .as_ref()
            .is_some_and(|v| v.as_str() >= crate::MODERN_VERSION.as_str());
        {
            let mut state = slot.state.write().await;
            // A restart can finish after `shutdown` ran; never leave that server running.
            // Checked under the slot's lock: `shutdown` sets the flag before it takes each
            // lock, so either it finds this server's stop token or this sees the flag.
            if self.inner.shutting_down.load(Ordering::SeqCst) {
                drop(state);
                let _ = service.cancel().await;
                return;
            }
            state.stop = Some(service.cancellation_token());
            state.service = Some(Arc::new(service));
            state.view.status = ServerStatus::Ready;
            state.view.revision = version.map(|v| v.to_string());
        }
        let Some(service) = slot.state.read().await.service.clone() else {
            return;
        };
        if modern && entry.log_level.is_some() {
            tracing::info!(
                server = %entry.name,
                "log_level ignored: the server uses MCP 2026-07-28, which has no logging/setLevel"
            );
        } else if let Some(level) = &entry.log_level
            && tokio::time::timeout(limit, set_log_level(service.peer(), &entry.name, level))
                .await
                .is_err()
        {
            tracing::warn!(server = %entry.name, "logging/setLevel got no answer in time");
        }
        self.refresh_lists(&slot).await;
        if modern {
            self.listen_for_changes(&slot, service.peer().clone(), limit)
                .await;
        }
        let manager = self.clone();
        let watched = slot.clone();
        let watcher = tokio::spawn(async move { manager.watch(watched, service).await });
        slot.state.write().await.watcher = Some(watcher);
    }

    /// A 2026-07-28 server reports list changes only on a `subscriptions/listen` stream:
    /// open one for the lists it says can change and feed it into the refresh path.
    async fn listen_for_changes(&self, slot: &Slot, peer: Peer<RoleClient>, limit: Duration) {
        let Some(info) = peer.peer_info() else {
            return;
        };
        let caps = &info.capabilities;
        let tools = caps.tools.as_ref().and_then(|c| c.list_changed) == Some(true);
        let resources = caps.resources.as_ref().and_then(|c| c.list_changed) == Some(true);
        let prompts = caps.prompts.as_ref().and_then(|c| c.list_changed) == Some(true);
        if !(tools || resources || prompts) {
            return;
        }
        let mut filter = SubscriptionFilter::builder();
        if tools {
            filter = filter.tools_list_changed();
        }
        if resources {
            filter = filter.resources_list_changed();
        }
        if prompts {
            filter = filter.prompts_list_changed();
        }
        let name = slot.entry.name.clone();
        let mut subscription = match tokio::time::timeout(limit, peer.listen(filter.build())).await
        {
            Ok(Ok(subscription)) => subscription,
            Ok(Err(error)) => {
                tracing::info!(server = %name, %error, "no list-change subscription");
                return;
            }
            Err(_) => {
                tracing::info!(server = %name, "list-change subscription got no answer in time");
                return;
            }
        };
        let refresh = self.inner.refresh.clone();
        let listener = tokio::spawn(async move {
            while let Ok(Some(_)) = subscription.next().await {
                if refresh.send(name.clone()).is_err() {
                    break;
                }
            }
        });
        let mut state = slot.state.write().await;
        if let Some(old) = state.listener.replace(listener) {
            old.abort();
        }
    }

    /// Waits until the server ends. A crash restarts a stdio server once; after that, or
    /// for an http server, the server stays failed.
    pub(super) async fn watch(&self, slot: Arc<Slot>, service: Arc<Service>) {
        // `waiting` would consume the service, which calls still share: poll instead.
        while !service.peer().is_transport_closed() {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let on_purpose =
            self.inner.shutting_down.load(Ordering::SeqCst) || slot.stopped.load(Ordering::SeqCst);
        {
            let mut state = slot.state.write().await;
            if state
                .service
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &service))
            {
                state.service = None;
                state.stop = None;
            }
            if let Some(listener) = state.listener.take() {
                listener.abort();
            }
        }
        // Let the service finish closing its transport (a stdio child is reaped) unless a
        // call still holds it; that call fails on the closed transport and drops it.
        if let Ok(service) = Arc::try_unwrap(service) {
            let _ = tokio::time::timeout(Duration::from_secs(10), service.waiting()).await;
        }
        if on_purpose {
            return;
        }
        let name = slot.entry.name.clone();
        let can_restart = slot.entry.transport == McpTransport::Stdio
            && slot.state.read().await.view.restarts == 0;
        {
            let mut state = slot.state.write().await;
            state.view.revision = None;
            state.view.status = ServerStatus::Failed("the server stopped unexpectedly".into());
        }
        let _ = self.inner.events.send(McpEvent::ServerStatus {
            server: name.clone(),
        });
        if !can_restart {
            return;
        }
        tracing::warn!(server = %name, "MCP server stopped; restarting it once");
        {
            let mut state = slot.state.write().await;
            state.view.restarts += 1;
            state.view.status = ServerStatus::Starting;
        }
        let manager = self.clone();
        // A new task: this one is the old watcher, which `connect` replaces.
        tokio::spawn(async move {
            manager.connect(slot).await;
            let _ = manager
                .inner
                .events
                .send(McpEvent::ServerStatus { server: name });
        });
    }

    /// Re-reads tools, resources and prompts. A server without resources or prompts
    /// answers "method not found"; that just means none. Each list gets the server's
    /// `timeout_secs` (asked at the same time), because a server that never answers one
    /// would otherwise hang `start` and with it the chat, game chat or MCP tool waiting on it.
    pub(super) async fn refresh_lists(&self, slot: &Slot) {
        let Some(peer) = slot
            .state
            .read()
            .await
            .service
            .as_ref()
            .map(|s| s.peer().clone())
        else {
            return;
        };
        let limit = Duration::from_secs(slot.entry.timeout_secs);
        let name = &slot.entry.name;
        let (tools, resources, templates, prompts) = tokio::join!(
            bounded(name, "tools", limit, peer.list_all_tools()),
            bounded(name, "resources", limit, peer.list_all_resources()),
            bounded(name, "templates", limit, peer.list_all_resource_templates()),
            bounded(name, "prompts", limit, peer.list_all_prompts()),
        );
        let mut state = slot.state.write().await;
        let Some(tools) = tools else {
            state.view.status = ServerStatus::Failed(format!(
                "did not list its tools within {} s",
                slot.entry.timeout_secs
            ));
            return;
        };
        let (resources, templates, prompts) = (
            resources.unwrap_or_default(),
            templates.unwrap_or_default(),
            prompts.unwrap_or_default(),
        );
        state.view.tools = tools
            .into_iter()
            .filter(|t| slot.entry.tool_enabled(&t.name))
            .collect();
        state.view.resources = resources;
        state.view.templates = templates;
        state.view.prompts = prompts;
    }
}

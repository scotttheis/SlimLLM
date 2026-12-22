use std::collections::HashMap;
use std::path::PathBuf;

use slimllm_core::models::{Entry, Kind};
use slimllm_mcp::models_hub::GetError;

/// A token whose value is never included in debug output.
#[derive(PartialEq, Eq)]
pub struct HfToken(String);

impl HfToken {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    pub(crate) fn into_inner(self) -> String {
        self.0
    }
}

impl std::fmt::Debug for HfToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HfToken([redacted])")
    }
}

/// Work requested from the model hub.
#[derive(Debug, PartialEq, Eq)]
pub enum HubAction {
    Fetch,
    Rescan(Option<PathBuf>),
    /// Ask for a folder, then rescan with it ("Look in another folder...").
    PickFolder,
    Get(String),
    Cancel(String),
    HfConnect(HfToken),
    HfDisconnect,
    OpenUrl(String),
}

/// Results and progress reported by the model hub backend.
#[derive(Debug)]
pub enum HubReply {
    Entries {
        available: bool,
        gpu_vram_mib: Option<u64>,
        result: Result<Vec<Entry>, String>,
    },
    DownloadProgress {
        id: String,
        done: u64,
        total: u64,
    },
    DownloadFinished {
        id: String,
        result: Result<bool, GetError>,
    },
    Cancelled {
        id: String,
        cancelled: bool,
    },
    HfStatus(Result<Option<String>, String>),
    HfConnected(Result<String, String>),
    HfDisconnected(Result<(), String>),
    UrlOpened(Result<(), String>),
}

/// Hugging Face connection state shown by the model list and status bar.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HfView {
    pub connected: bool,
    pub name: Option<String>,
    /// A chosen or attempted entry needs sign-in and no token is saved.
    pub attention: bool,
}

/// State for the combined Chat, Audio and Voice model hub.
#[derive(Debug, Default)]
pub struct HubState {
    pub available: bool,
    /// The first model-list answer has arrived (even if the hub is unavailable).
    pub listed: bool,
    pub entries: Vec<Entry>,
    pub gpu_vram_mib: Option<u64>,
    pub downloading: HashMap<String, (u64, u64)>,
    pub hf: HfView,
    pub last_error: Option<String>,
    /// `last_error` came from reading the list, so a list that arrives clears it. Any other
    /// error stays: a list follows every download, and would wipe why it failed.
    pub list_failed: bool,
    /// A downloaded Chat entry that must be refreshed into the engine before loading.
    pub load_when_done: Option<String>,
}

impl HubState {
    /// Entries for one model kind, preserving the hub's order.
    pub fn by_kind(&self, kind: Kind) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |entry| entry.kind == kind)
    }

    /// The hub entry that backs a chosen Chat engine id.
    pub fn chat_entry(&self, engine_id: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.kind == Kind::Chat && entry.engine_id.as_deref() == Some(engine_id))
    }

    /// Apply a hub result to the visible state.
    pub fn on_reply(&mut self, reply: HubReply) {
        match reply {
            HubReply::Entries {
                available,
                gpu_vram_mib,
                result,
            } => {
                self.available = available;
                self.listed = true;
                self.gpu_vram_mib = gpu_vram_mib;
                match result {
                    Ok(entries) => {
                        self.entries = entries;
                        if std::mem::take(&mut self.list_failed) {
                            self.last_error = None;
                        }
                    }
                    Err(error) => {
                        self.last_error = Some(error);
                        self.list_failed = true;
                    }
                }
            }
            HubReply::DownloadProgress { id, done, total } => {
                self.downloading.insert(id, (done, total));
            }
            HubReply::DownloadFinished { id, result } => {
                self.downloading.remove(&id);
                self.list_failed = false;
                // An Audio or Voice model that ends must not drop a Chat model's load.
                if self.load_when_done.as_ref() == Some(&id) {
                    self.load_when_done = None;
                }
                match result {
                    Ok(needs_refresh) => {
                        if needs_refresh {
                            self.load_when_done = Some(id);
                        }
                        self.last_error = None;
                    }
                    Err(GetError::NeedsSignIn(_)) => {
                        self.hf.attention = !self.hf.connected;
                        self.last_error = None;
                    }
                    Err(GetError::Cancelled) => self.last_error = None,
                    Err(error) => self.last_error = Some(error.to_string()),
                }
            }
            HubReply::Cancelled { id, cancelled } => {
                if cancelled {
                    self.downloading.remove(&id);
                }
            }
            HubReply::HfStatus(result) => match result {
                Ok(Some(name)) => {
                    self.hf.connected = true;
                    self.hf.name = Some(name);
                    self.hf.attention = false;
                }
                Ok(None) => {
                    self.hf.connected = false;
                    self.hf.name = None;
                }
                Err(error) => self.last_error = Some(error),
            },
            HubReply::HfConnected(result) => match result {
                Ok(name) => {
                    self.hf.connected = true;
                    self.hf.name = Some(name);
                    self.hf.attention = false;
                    self.last_error = None;
                }
                Err(error) => self.last_error = Some(error),
            },
            HubReply::HfDisconnected(result) => match result {
                Ok(()) => {
                    self.hf.connected = false;
                    self.hf.name = None;
                    self.last_error = None;
                }
                Err(error) => self.last_error = Some(error),
            },
            // Success says nothing: the terms note it was opened from must stay.
            HubReply::UrlOpened(result) => {
                if let Err(error) = result {
                    self.last_error = Some(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HfToken, HubAction, HubReply, HubState};
    use slimllm_core::models::Kind;
    use slimllm_mcp::models_hub::GetError;

    #[test]
    fn entries_reply_sets_availability_and_list() {
        let mut state = HubState::default();
        state.on_reply(HubReply::Entries {
            available: true,
            gpu_vram_mib: Some(16_376),
            result: Ok(Vec::new()),
        });

        assert!(state.available);
        assert!(state.entries.is_empty());
        assert_eq!(state.gpu_vram_mib, Some(16_376));
        assert_eq!(state.last_error, None);
    }

    #[test]
    fn list_helpers_return_no_match_when_the_list_is_empty() {
        let state = HubState::default();
        assert_eq!(state.by_kind(Kind::Chat).count(), 0);
        assert!(state.chat_entry("engine-id").is_none());
    }

    #[test]
    fn list_and_url_failures_keep_plain_error_text() {
        let mut state = HubState::default();
        state.on_reply(HubReply::Entries {
            available: false,
            gpu_vram_mib: None,
            result: Err("Could not scan the model folders.".into()),
        });
        assert!(!state.available);
        assert_eq!(
            state.last_error.as_deref(),
            Some("Could not scan the model folders.")
        );

        state.on_reply(HubReply::UrlOpened(Err(
            "Could not open the web page.".into()
        )));
        assert_eq!(
            state.last_error.as_deref(),
            Some("Could not open the web page.")
        );
    }

    #[test]
    fn progress_is_stored_and_cleared_when_download_finishes() {
        let mut state = HubState::default();
        state.on_reply(HubReply::DownloadProgress {
            id: "model".into(),
            done: 4,
            total: 10,
        });
        assert_eq!(state.downloading.get("model"), Some(&(4, 10)));

        state.on_reply(HubReply::DownloadFinished {
            id: "model".into(),
            result: Ok(true),
        });
        assert!(!state.downloading.contains_key("model"));
        assert_eq!(state.load_when_done.as_deref(), Some("model"));
    }

    #[test]
    fn needs_sign_in_sets_attention_without_a_token() {
        let mut state = HubState::default();
        state.on_reply(HubReply::DownloadFinished {
            id: "gated".into(),
            result: Err(GetError::NeedsSignIn("Gated model".into())),
        });

        assert!(state.hf.attention);
        assert!(!state.hf.connected);
    }

    #[test]
    fn needs_terms_keeps_the_model_page_in_plain_language_error() {
        let mut state = HubState::default();
        state.on_reply(HubReply::DownloadFinished {
            id: "gated".into(),
            result: Err(GetError::NeedsTerms {
                name: "Gated model".into(),
                page: "https://huggingface.co/example/model".into(),
            }),
        });

        let error = state.last_error.as_deref().unwrap_or_default();
        assert!(error.contains("Gated model"));
        assert!(error.contains("https://huggingface.co/example/model"));
    }

    #[test]
    fn failed_download_uses_the_plain_error_text() {
        let mut state = HubState::default();
        state.on_reply(HubReply::DownloadFinished {
            id: "model".into(),
            result: Err(GetError::Failed("Not enough free space.".into())),
        });

        assert_eq!(state.last_error.as_deref(), Some("Not enough free space."));
    }

    #[test]
    fn the_list_after_a_failed_download_keeps_the_reason() {
        let list = || HubReply::Entries {
            available: true,
            gpu_vram_mib: None,
            result: Ok(Vec::new()),
        };
        let mut state = HubState::default();
        state.on_reply(HubReply::DownloadFinished {
            id: "model".into(),
            result: Err(GetError::Failed("Not enough free space.".into())),
        });
        state.on_reply(list());
        assert_eq!(state.last_error.as_deref(), Some("Not enough free space."));

        // An error of the list itself goes away with the next good list.
        state.on_reply(HubReply::Entries {
            available: true,
            gpu_vram_mib: None,
            result: Err("Cannot read the config.".into()),
        });
        state.on_reply(list());
        assert_eq!(state.last_error, None);
    }

    #[test]
    fn another_models_end_does_not_drop_the_pending_load() {
        for result in [Ok(false), Err(GetError::Cancelled)] {
            let mut state = HubState {
                load_when_done: Some("chat".into()),
                ..HubState::default()
            };
            state.on_reply(HubReply::DownloadFinished {
                id: "voice".into(),
                result,
            });
            assert_eq!(state.load_when_done.as_deref(), Some("chat"));
        }
    }

    #[test]
    fn cancellation_clears_progress_and_success_sets_hugging_face_name() {
        let mut state = HubState::default();
        state.downloading.insert("model".into(), (2, 9));
        state.on_reply(HubReply::Cancelled {
            id: "model".into(),
            cancelled: true,
        });
        assert!(!state.downloading.contains_key("model"));

        state.on_reply(HubReply::HfConnected(Ok("Sam".into())));
        assert!(state.hf.connected);
        assert_eq!(state.hf.name.as_deref(), Some("Sam"));
        assert!(!state.hf.attention);
    }

    #[test]
    fn hf_status_and_disconnect_update_connection_state() {
        let mut state = HubState::default();
        state.on_reply(HubReply::HfStatus(Ok(Some("Sam".into()))));
        assert!(state.hf.connected);
        assert_eq!(state.hf.name.as_deref(), Some("Sam"));

        state.on_reply(HubReply::HfDisconnected(Ok(())));
        assert!(!state.hf.connected);
        assert_eq!(state.hf.name, None);

        state.on_reply(HubReply::HfStatus(Ok(None)));
        assert!(!state.hf.connected);
        assert_eq!(state.hf.name, None);
    }

    #[test]
    fn action_debug_redacts_hugging_face_token() {
        let action = HubAction::HfConnect(HfToken::new("secret-token".into()));
        assert!(!format!("{action:?}").contains("secret-token"));
    }

    #[test]
    fn backend_can_consume_the_token_value() {
        assert_eq!(
            HfToken::new("secret-token".into()).into_inner(),
            "secret-token"
        );
    }
}

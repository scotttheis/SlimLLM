//! "Release all models": frees the graphics card from whatever holds it, even another
//! SlimLLM program that loaded a model and never let go.

use super::handoff::{self, EngineHost};
use super::lease::{self, Lease, LeaseCheck, Owner};
use crate::paths::AppPaths;
use crate::{Error, Result};

#[derive(Clone, Debug, Default)]
pub struct ReleasedAll {
    /// The Audio or Images hold that was broken.
    pub lease: Option<Lease>,
    /// Chat models that were unloaded.
    pub chat_models: Vec<String>,
    pub engine_restarted: bool,
}

impl ReleasedAll {
    /// What happened, in words for the person.
    #[must_use]
    pub fn message(&self) -> String {
        let mut parts = Vec::new();
        if let Some(lease) = &self.lease {
            parts.push(format!(
                "Released the {} model {}.",
                lease.owner_name(),
                lease.model
            ));
            // Audio's model lives inside the program that loaded it, not in a process of
            // its own that could be stopped.
            if Owner::from_str(&lease.owner) == Some(Owner::Audio) {
                parts.push(format!(
                    "If the memory is still in use, close the program that loaded it (pid {}).",
                    lease.pid
                ));
            }
        }
        if !self.chat_models.is_empty() {
            parts.push(format!("Unloaded {}.", self.chat_models.join(", ")));
        }
        if parts.is_empty() {
            "No models were loaded.".to_owned()
        } else {
            parts.join(" ")
        }
    }
}

/// The hold another living program has on the card: what `release_all` needs `force` for.
#[must_use]
pub fn held_elsewhere(paths: &AppPaths) -> Option<Lease> {
    match lease::check_lease(paths) {
        LeaseCheck::Held(held) if held.pid != std::process::id() => Some(held),
        _ => None,
    }
}

/// Unloads every Chat model and breaks a hold by Audio or Images. A hold of this process
/// is left alone: the caller unloads its own models in order. A hold of another living
/// program is broken only with `force`, and nothing at all is done without it.
pub async fn release_all(
    host: &dyn EngineHost,
    paths: &AppPaths,
    force: bool,
) -> Result<ReleasedAll> {
    let mut done = ReleasedAll::default();
    let held = match lease::check_lease(paths) {
        LeaseCheck::Free => None,
        LeaseCheck::Stale(old) => old,
        LeaseCheck::Held(held) if held.pid == std::process::id() => None,
        LeaseCheck::Held(held) if !force => {
            return Err(Error::Message(format!(
                "{} is held by another program (pid {}, model {}). Releasing stops what it is \
                 doing; ask the person, then call again with force=true.",
                held.owner_name(),
                held.pid,
                held.model
            )));
        }
        LeaseCheck::Held(held) => {
            handoff::kill_child(&held).await;
            lease::remove_lease(paths);
            Some(held)
        }
        LeaseCheck::Unavailable => {
            return Err(Error::Message(
                "cannot check the GPU lease; refusing to release it".into(),
            ));
        }
    };
    if held.as_ref().is_some_and(|old| old.restart_engine) {
        host.start_engine().await?;
        done.engine_restarted = true;
    }
    done.lease = held;
    for model in host.loaded_models().await? {
        host.unload(&model).await?;
        done.chat_models.push(model);
    }
    Ok(done)
}

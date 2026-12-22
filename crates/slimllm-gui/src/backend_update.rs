//! Looking for a newer version when the app opens, and putting it in place when asked.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

use slimllm_core::download::Cancel;
use slimllm_core::setup::download_client;
use slimllm_core::updates::{self, Offer};

use super::Backend;
use crate::state::Reply;
use crate::update_ui::UpdateReply;

/// Where releases are asked for and downloads are prepared.
#[derive(Clone, Debug, Default)]
pub(crate) struct UpdateWork {
    pub feed: String,
    pub staging: PathBuf,
}

impl Backend {
    /// Once per start. Offline or unreleased: the app carries on and says nothing.
    pub(crate) fn check_for_update(&self) {
        let feed = self.updates.feed.clone();
        if feed.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            if let Ok(folder) = updates::program_dir() {
                updates::remove_leftovers(&folder);
            }
            let found = async {
                let client = download_client().map_err(|e| e.to_string())?;
                updates::check(&client, &feed, env!("CARGO_PKG_VERSION")).await
            };
            match found.await {
                Ok(Some(offer)) => {
                    tx.send(0, Reply::Update(UpdateReply::Available(offer)));
                }
                Ok(None) => {}
                Err(error) => tracing::info!("could not look for a newer version: {error}"),
            }
        });
    }

    /// About > Check for updates: the same check, but it always answers.
    pub(crate) fn check_for_update_now(&self) {
        let feed = self.updates.feed.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let found = async {
                let client = download_client().map_err(|e| e.to_string())?;
                updates::check(&client, &feed, env!("CARGO_PKG_VERSION")).await
            };
            let found = found.await;
            tx.send(0, Reply::Update(UpdateReply::Checked(found)));
        });
    }

    pub(crate) fn install_update(&self, offer: Offer) {
        let staging = self.updates.staging.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let shown = AtomicU8::new(0);
            let report = |p: slimllm_core::download::Progress| {
                let percent = (p.bytes_done * 100 / p.bytes_total.max(1)).min(100) as u8;
                if shown.swap(percent, Ordering::Relaxed) != percent {
                    tx.send(0, Reply::Update(UpdateReply::Percent(percent)));
                }
            };
            let result = async {
                let client = download_client().map_err(|e| e.to_string())?;
                let folder = updates::program_dir()?;
                updates::install(&client, &offer, &folder, &staging, &Cancel::new(), &report)
                    .await
                    .map(|_| ())
            }
            .await;
            tx.send(0, Reply::Update(UpdateReply::Done(result)));
        });
    }
}

//! Follows one picture turn to its end for `slimllm image create|edit|retry`: prints a line
//! per progress change; Ctrl-C stops the picture.

use anyhow::bail;
use slimllm_image::ops_types::{Started, Status};
use slimllm_image::store_types::TurnStatus;
use slimllm_image::{Images, Phase};

/// Waits until `started` ends and returns how it ended. The first Ctrl-C calls `stop()`; the
/// turn then ends as `Stopped`.
pub(crate) async fn follow(images: &Images, started: &Started) -> anyhow::Result<TurnStatus> {
    let mut rx = images.subscribe();
    let mut shown: Option<String> = None;
    let mut stop_sent = false;
    loop {
        let status = rx.borrow_and_update().clone();
        if let Some(end) = finished(&status, started) {
            return Ok(end);
        }
        let changed_line =
            progress_line(&status, started).filter(|line| shown.as_deref() != Some(line.as_str()));
        if let Some(line) = changed_line {
            println!("{line}");
            shown = Some(line);
        }
        tokio::select! {
            changed = rx.changed() => {
                if changed.is_err() {
                    bail!("The picture maker stopped unexpectedly.");
                }
            }
            _ = tokio::signal::ctrl_c(), if !stop_sent => {
                stop_sent = true;
                images.stop();
                println!("Stopping...");
            }
        }
    }
}

/// How the turn ended, once the worker has recorded it as the last one.
fn finished(status: &Status, started: &Started) -> Option<TurnStatus> {
    let (last, end) = status.last.as_ref()?;
    (last.conversation == started.conversation && last.turn == started.turn).then_some(*end)
}

/// `Step 3 of 8 (37 %)`, for the turn `started` while it is the one being made.
pub(crate) fn progress_line(status: &Status, started: &Started) -> Option<String> {
    let current = status.current.as_ref()?;
    if current.conversation != started.conversation || current.turn != started.turn {
        return None;
    }
    let progress = status.progress?;
    let what = match progress.phase {
        Phase::Starting => "Starting".to_string(),
        Phase::Reading => "Reading the pictures".to_string(),
        Phase::Drawing { step, total } => format!("Step {step} of {total}"),
        Phase::Finishing => "Finishing".to_string(),
    };
    Some(format!("{what} ({} %)", progress.percent))
}

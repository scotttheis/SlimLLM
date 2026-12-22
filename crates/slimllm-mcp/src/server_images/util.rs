//! JSON builders shared by the Images tools. Never put the engine's port, key or paths here.

use serde_json::{Value, json};
use slimllm_image::ops_types::{Started, State, Status};
use slimllm_image::store_types::TurnStatus;
use slimllm_image::{ImageError, Phase, Ready, Strategy};

/// `{conversation, turn, status: "running"}`: what image_create, image_edit and image_retry
/// answer at once.
pub(crate) fn started_json(started: &Started) -> Value {
    json!({
        "conversation": started.conversation,
        "turn": started.turn,
        "status": "running",
    })
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Idle => "idle",
        State::Working => "working",
        State::Loading => "loading",
        State::Releasing => "releasing",
    }
}

pub(crate) fn turn_status_name(status: TurnStatus) -> &'static str {
    match status {
        TurnStatus::Running => "running",
        TurnStatus::Done => "done",
        TurnStatus::Stopped => "stopped",
        TurnStatus::Failed => "failed",
    }
}

fn strategy_name(strategy: Strategy) -> &'static str {
    match strategy {
        Strategy::Resident => "resident",
        Strategy::Staged => "staged",
        Strategy::StagedFromDisk => "staged_from_disk",
    }
}

/// The image_status result.
/// `loaded_elsewhere`: another running SlimLLM program has the model loaded.
pub(crate) fn status_json(status: &Status, ready: Ready, loaded_elsewhere: bool) -> Value {
    let (phase, step, total) = match status.progress.map(|p| p.phase) {
        None => (Value::Null, Value::Null, Value::Null),
        Some(Phase::Starting) => (json!("starting"), Value::Null, Value::Null),
        Some(Phase::Reading) => (json!("reading"), Value::Null, Value::Null),
        Some(Phase::Drawing { step, total }) => (json!("drawing"), json!(step), json!(total)),
        Some(Phase::Finishing) => (json!("finishing"), Value::Null, Value::Null),
    };
    json!({
        "state": state_name(status.state),
        "phase": phase,
        "percent": status.progress.map(|p| p.percent),
        "step": step,
        "total": total,
        "current": status.current.as_ref().map(|c| json!({
            "conversation": c.conversation,
            "turn": c.turn,
        })),
        "last": status.last.as_ref().map(|(s, t)| json!({
            "conversation": s.conversation,
            "turn": s.turn,
            "status": turn_status_name(*t),
        })),
        "plan": status.plan.as_ref().map(|p| json!({
            "strategy": strategy_name(p.strategy),
            "budget_mib": p.budget_mib,
            "description": p.describe(),
        })),
        "memory": status.memory.as_ref().map(|m| json!({
            "vram_total_mib": m.vram_total_mib,
            "vram_free_mib": m.vram_free_mib,
            "ram_free_mib": m.ram_free_mib,
        })),
        "holds_gpu": status.holds_gpu,
        "loaded": status.loaded || loaded_elsewhere,
        "ready": {
            "model": ready.model,
            "engine": ready.engine,
            "cuda": ready.cuda,
        },
    })
}

/// The error's own sentence: it is written for the person.
pub(crate) fn error_text(error: ImageError) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use slimllm_image::{Memory, Plan, Progress};

    fn started() -> Started {
        Started {
            conversation: "c1".into(),
            turn: "t1".into(),
        }
    }

    #[test]
    fn started_has_ids_and_running() {
        let v = started_json(&started());
        assert_eq!(v["conversation"], "c1");
        assert_eq!(v["turn"], "t1");
        assert_eq!(v["status"], "running");
    }

    #[test]
    fn idle_status_has_every_field_and_null_plan() {
        let ready = Ready {
            model: true,
            engine: false,
            cuda: true,
        };
        let v = status_json(&Status::default(), ready, false);
        let obj = v.as_object().expect("object");
        for key in [
            "state",
            "phase",
            "percent",
            "step",
            "total",
            "current",
            "last",
            "plan",
            "memory",
            "holds_gpu",
            "loaded",
            "ready",
        ] {
            assert!(obj.contains_key(key), "missing {key}");
        }
        assert_eq!(v["state"], "idle");
        assert!(v["plan"].is_null());
        assert!(v["memory"].is_null());
        assert!(v["current"].is_null());
        assert_eq!(v["ready"]["model"], true);
        assert_eq!(v["ready"]["engine"], false);
        assert_eq!(v["ready"]["cuda"], true);
        assert_eq!(v["holds_gpu"], false);
        assert_eq!(v["loaded"], false);
        let elsewhere = status_json(&Status::default(), ready, true);
        assert_eq!(elsewhere["loaded"], true);
    }

    #[test]
    fn working_status_reports_progress_plan_and_last() {
        let status = Status {
            state: State::Working,
            current: Some(started()),
            progress: Some(Progress {
                phase: Phase::Drawing { step: 3, total: 8 },
                percent: 40,
            }),
            last: Some((started(), TurnStatus::Done)),
            plan: Some(Plan {
                strategy: Strategy::Staged,
                budget_mib: 8192,
            }),
            memory: Some(Memory {
                vram_total_mib: 12288,
                vram_free_mib: 10000,
                ram_free_mib: 20000,
            }),
            holds_gpu: true,
            loaded: true,
            output_warning: None,
        };
        let v = status_json(&status, Ready::default(), false);
        assert_eq!(v["loaded"], true);
        assert_eq!(v["state"], "working");
        assert_eq!(v["phase"], "drawing");
        assert_eq!(v["percent"], 40);
        assert_eq!(v["step"], 3);
        assert_eq!(v["total"], 8);
        assert_eq!(v["current"]["turn"], "t1");
        assert_eq!(v["last"]["status"], "done");
        assert_eq!(v["plan"]["strategy"], "staged");
        assert_eq!(v["plan"]["budget_mib"], 8192);
        assert!(v["plan"]["description"].is_string());
        assert_eq!(v["memory"]["vram_total_mib"], 12288);
        assert_eq!(v["memory"]["vram_free_mib"], 10000);
        assert_eq!(v["memory"]["ram_free_mib"], 20000);
        assert_eq!(v["holds_gpu"], true);
    }

    #[test]
    fn error_text_is_the_errors_sentence() {
        assert_eq!(
            error_text(ImageError::Busy),
            "A picture is already being made. Wait for it or press Stop."
        );
    }
}

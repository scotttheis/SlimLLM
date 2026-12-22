//! Images checks for `slimllm doctor`: what is installed, and the plan a picture would get now.

use std::time::Duration;

use slimllm_core::engine::lease::{LeaseCheck, Owner, check_lease};
use slimllm_image::probe::RealProbe;
use slimllm_image::{Images, Memory, MemoryProbe, plan};

use crate::Ctx;

use super::{Level, Report};

type Line = (Level, String, String);

pub(super) async fn check(ctx: &Ctx, report: &mut Report) {
    let deps = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|exe| {
            Images::real_deps(
                ctx.paths.clone(),
                ctx.config.clone(),
                ctx.config_path.clone(),
                Duration::from_secs(600),
                exe,
            )
            .map_err(|error| error.to_string())
        });
    let deps = match deps {
        Ok(deps) => deps,
        Err(error) => {
            report.line(
                Level::Warn,
                "images",
                &format!("cannot check Images: {error}"),
                "run doctor again after reinstalling SlimLLM",
            );
            return;
        }
    };

    let model =
        slimllm_image::worker_types::real_bundle_finder(&deps.paths, &deps.bundle_models_dir)()
            .is_ok();
    let engine = (deps.engine_program)().is_some();
    let cuda = (deps.cuda_ok)();
    let (level, detail, fix) =
        presence_line(model, engine, cuda.as_ref().err().map(String::as_str));
    report.line(level, "images", &detail, &fix);
    if !(model && engine) {
        return;
    }

    let images_lease = match check_lease(&ctx.paths) {
        LeaseCheck::Held(lease) => Owner::from_str(&lease.owner) == Some(Owner::Images),
        LeaseCheck::Unavailable => {
            report.line(
                Level::Fail,
                "Images GPU lease",
                "could not check who holds the graphics card",
                "check access to the SlimLLM data folder",
            );
            return;
        }
        LeaseCheck::Free | LeaseCheck::Stale(_) => false,
    };
    let memory = tokio::task::spawn_blocking(|| RealProbe.read())
        .await
        .ok()
        .flatten();
    let chat_mib = slimllm_core::engine::control::status(&ctx.paths)
        .await
        .ok()
        .and_then(|status| status.engine_vram_mb)
        .unwrap_or(0);
    let (level, detail, fix) = memory_line(memory.as_ref(), chat_mib, images_lease);
    report.line(level, "images memory", &detail, &fix);
}

/// `cuda_missing`: the list of missing CUDA libraries, when there is one.
fn presence_line(model: bool, engine: bool, cuda_missing: Option<&str>) -> Line {
    if model && engine && cuda_missing.is_none() {
        return (
            Level::Ok,
            "model, engine and CUDA libraries are there".into(),
            String::new(),
        );
    }
    let mut missing = Vec::new();
    let mut fixes = Vec::new();
    if !model {
        missing.push("the image model".to_string());
        fixes.push("get the image model in the model list".to_string());
    }
    if !engine {
        missing.push("the image engine".to_string());
        fixes.push(
            "run `slimllm setup --images` (or `setup_install` with image_engine)".to_string(),
        );
    }
    if let Some(list) = cuda_missing {
        missing.push(format!("the CUDA libraries ({list})"));
        fixes.push(format!(
            "Images needs NVIDIA's CUDA libraries ({list} missing); download them once in Setup"
        ));
    }
    (
        Level::Warn,
        format!(
            "Images is not ready (optional): missing {}",
            missing.join(", ")
        ),
        fixes.join("; "),
    )
}

fn gb(mib: u32) -> String {
    format!("{:.1} GB", f64::from(mib) / 1024.0)
}

fn memory_line(memory: Option<&Memory>, chat_mib: u32, images_lease: bool) -> Line {
    if images_lease {
        return (
            Level::Ok,
            "in use by Images now; no estimate while a picture engine runs".into(),
            String::new(),
        );
    }
    let Some(memory) = memory else {
        return (
            Level::Warn,
            "no NVIDIA driver".into(),
            "install the NVIDIA driver".into(),
        );
    };
    // Chat gives the card back before a picture is made.
    let mut adjusted = memory.clone();
    adjusted.vram_free_mib = memory.vram_free_mib.saturating_add(chat_mib);
    match plan::plan(&adjusted) {
        Ok(chosen) => (
            Level::Ok,
            format!(
                "a picture made now would use: {} (graphics card {}, {} free once Chat steps aside; {} memory free)",
                chosen.describe(),
                gb(adjusted.vram_total_mib),
                gb(adjusted.vram_free_mib),
                gb(adjusted.ram_free_mib),
            ),
            String::new(),
        ),
        Err(error) => (
            Level::Warn,
            error.to_string(),
            "close other programs that use the graphics card".into(),
        ),
    }
}

#[cfg(test)]
#[path = "doctor_images_tests.rs"]
mod tests;

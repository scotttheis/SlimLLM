//! Demo content for the Images screenshot (`SLIMLLM_GUI_SHOT_IMAGES_DEMO=true`). The pictures
//! are drawn in memory and written to a folder under the system temp folder, never to the
//! Images store or the repo, and the state is never saved.

use std::path::{Path, PathBuf};

use eframe::egui;
use slimllm_image::Size;
use slimllm_image::ops_types::{Started, State, Status};
use slimllm_image::plan::Strategy;
use slimllm_image::store_types::{
    Conversation, Input, MadeWith, Turn, TurnKind, TurnResult, TurnStatus,
};
use slimllm_image::{Phase, Progress};

use crate::image_state::{Confirm, Doomed};
use crate::state::GuiState;

const ID: &str = "20261211-090000-demo01";

/// A soft diagonal gradient with a bright disc: a stand-in for a finished picture.
fn placeholder(width: usize, height: usize, hue: [u8; 3]) -> egui::ColorImage {
    let mut pixels = Vec::with_capacity(width * height);
    let (cx, cy) = (width as f32 * 0.5, height as f32 * 0.4);
    for y in 0..height {
        for x in 0..width {
            let t = (x + y) as f32 / (width + height) as f32;
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let sun = (1.0 - d / (height as f32 * 0.35)).clamp(0.0, 1.0);
            let mix = |c: u8, k: f32| {
                let base = f32::from(c) * (0.35 + 0.65 * (1.0 - t));
                (base + (255.0 - base) * sun * k).clamp(0.0, 255.0) as u8
            };
            pixels.push(egui::Color32::from_rgb(
                mix(hue[0], 0.9),
                mix(hue[1], 0.8),
                mix(hue[2], 0.6),
            ));
        }
    }
    egui::ColorImage {
        size: [width, height],
        pixels,
        source_size: egui::vec2(width as f32, height as f32),
    }
}

fn turn(id: &str, prompt: &str, status: TurnStatus, result: Option<TurnResult>) -> Turn {
    let done = status == TurnStatus::Done;
    Turn {
        id: id.into(),
        kind: TurnKind::Create,
        prompt: prompt.into(),
        created: "2026-12-11T09:00:00Z".into(),
        inputs: Vec::new(),
        size: Size {
            width: 512,
            height: 512,
        },
        status,
        error: None,
        result,
        made_with: done.then(|| MadeWith {
            engine: "demo".into(),
            bundle: "demo".into(),
            seed: 7,
            steps: 8,
            strategy: Strategy::Resident,
            budget_mib: 0,
            seconds: 14.0,
        }),
        memory: Vec::new(),
        sent: None,
        copy: None,
    }
}

/// Fills `state.image` with one finished turn, one running turn (5 of 8 steps) and two
/// attached thumbnails.
pub fn install(state: &mut GuiState, dir: &Path) -> std::io::Result<()> {
    let folder = dir.join("conversations").join(ID);
    std::fs::create_dir_all(&folder)?;
    let made = |name: &str, hue: [u8; 3]| -> std::io::Result<PathBuf> {
        let path = folder.join(name);
        crate::shot_png::write(
            &path,
            &placeholder(
                if name.starts_with("ref") { 128 } else { 512 },
                if name.starts_with("ref") { 128 } else { 150 },
                hue,
            ),
        )?;
        Ok(path)
    };
    made("t1.png", [70, 120, 200])?;
    let attached = vec![
        made("ref1.png", [200, 120, 60])?,
        made("ref2.png", [90, 170, 110])?,
    ];
    let done = turn(
        "t1",
        "A small lighthouse on a green cliff at sunrise, painted in soft watercolours, with \
         a narrow stone path winding up to the door, a few white gulls circling overhead, \
         gentle waves breaking on the dark rocks below, warm orange light spreading across \
         the sky, long shadows on the grass, and a tiny red fishing boat far out on the \
         calm water near the horizon",
        TurnStatus::Done,
        Some(TurnResult {
            file: "t1.png".into(),
            width: 512,
            height: 150,
            sha256: String::new(),
        }),
    );
    let mut running = turn(
        "t2",
        "The same lighthouse in a storm, with waves",
        TurnStatus::Running,
        None,
    );
    running.inputs.push(Input::Turn { turn: "t1".into() });
    let started = Started {
        conversation: ID.into(),
        turn: "t2".into(),
    };
    let image = &mut state.image;
    image.conversations = vec![crate::image_state::ConversationRow {
        id: ID.into(),
        title: "Lighthouse".into(),
        updated: "2026-12-11T09:05:00Z".into(),
        pictures: 1,
        newest_picture: Some(folder.join("t1.png")),
    }];
    image.enabled = true;
    image.images_dir = Some(dir.to_path_buf());
    image.attached = attached;
    image.input = "Add a red roof".into();
    image.current = Some(Conversation {
        removed_up_to: 0,
        format_version: 1,
        revision: 1,
        id: ID.into(),
        title: "Lighthouse".into(),
        created: "2026-12-11T09:00:00Z".into(),
        updated: "2026-12-11T09:05:00Z".into(),
        turns: vec![done, running],
    });
    image.status = Status {
        state: State::Working,
        current: Some(started),
        progress: Some(Progress {
            phase: Phase::Drawing { step: 5, total: 8 },
            percent: 62,
        }),
        holds_gpu: true,
        ..Status::default()
    };
    Ok(())
}

/// Shows the part of the Pictures list a screenshot run asks for.
pub fn show_list(state: &mut GuiState, part: &str) {
    let image = &mut state.image;
    let id = ID.to_owned();
    let title = "Lighthouse".to_owned();
    let what = match part {
        "menu" => return image.open_row_menu = Some(id),
        "rename" => return image.renaming = Some((id, title)),
        "delete" => Doomed::One { id, title },
        _ => Doomed::All,
    };
    image.confirm = Some(Confirm {
        what,
        needs_folder: false,
    });
}

//! Does what a model tells the character in detail: poses, motions, how it looks, and the
//! lists of what there is. The order comes as a window request and is answered in a file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Value, json};
use slimllm_avatar::look::color_text;
use slimllm_avatar::{
    Clip, FEELINGS, LISTS, Model, Moves, READY, SWITCHES, Step, Style, catalog, read_vrma,
    ready_worn,
};
use slimllm_core::avatar_motions;
use slimllm_core::gestures::IDS;
use slimllm_core::window::{AvatarOrder, AvatarReply, MotionOrder, avatar_reply_file};

use super::{AvatarView, Now, Shown, Source};

const PAUSED: &str = "The character is paused, so it cannot move. Ask the user, or use avatar_set with paused false.";
/// A tab nobody has looked at for this long is moved on before its picture is taken...
const UNSEEN: Duration = Duration::from_millis(300);
/// ...by so many seconds, so that a pose has been reached.
const CATCH_UP: f32 = 2.0;

pub struct Waiting {
    dir: PathBuf,
    id: u64,
    order: AvatarOrder,
}

pub type Done = Result<AvatarReply, String>;

pub fn said(text: impl Into<String>, data: Value) -> AvatarReply {
    AvatarReply {
        text: text.into(),
        data,
        ..AvatarReply::default()
    }
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// The motions there are, by kind.
fn motions(dir: &Path) -> Value {
    json!({
        "ready_made": &READY[..],
        "moods": &FEELINGS[..],
        "gestures": IDS,
        "kept": avatar_motions::list(dir),
    })
}

fn kept(dir: &Path, name: &str, model: &Model) -> Result<Option<Clip>, String> {
    let Some(file) = avatar_motions::file(dir, name) else {
        return Ok(None);
    };
    recorded(&file, model).map(|(clip, _)| Some(clip))
}

/// A motion from a file, and the file's bytes.
fn recorded(file: &Path, model: &Model) -> Result<(Clip, Vec<u8>), String> {
    let cannot = |why: String| format!("cannot read the motion: {why}");
    let size = std::fs::metadata(file).map_err(|e| cannot(e.to_string()))?;
    if size.len() > avatar_motions::MAX_BYTES {
        return Err(cannot("it is bigger than 30 MB".into()));
    }
    let bytes = std::fs::read(file).map_err(|e| cannot(e.to_string()))?;
    let clip = if file.extension().is_some_and(|kind| kind == "json") {
        let motion: Moves = serde_json::from_slice(&bytes).map_err(|e| cannot(e.to_string()))?;
        motion.clip(model)
    } else {
        read_vrma(&bytes, model)
    };
    Ok((clip.map_err(|error| cannot(error.to_string()))?, bytes))
}

impl Shown {
    fn play(&mut self, clip: Clip, style: Style) {
        if let Some(gesture) = clip.gesture {
            self.alive.play(gesture, style);
        }
        self.alive.idle.drive.play(&self.model, clip);
    }

    fn pose(&mut self, step: Option<Value>, hold: Option<f32>, release: &[String]) -> Done {
        let step: Option<Step> = step.map(read).transpose()?;
        let clip = step.map(|mut step| {
            step.wait = hold.unwrap_or(0.0);
            let seconds = step.seconds;
            let motion = Moves {
                steps: vec![step],
                repeat: false,
                hammer: false,
            };
            motion.clip(&self.model).map(|clip| (clip, seconds))
        });
        let clip = clip.transpose().map_err(|error| error.to_string())?;
        let drive = &mut self.alive.idle.drive;
        for name in release {
            if name.eq_ignore_ascii_case("all") {
                drive.release();
            } else if !drive.release_one(&self.model, name) {
                return Err(format!("nothing named '{name}' is held"));
            }
        }
        let Some((mut clip, seconds)) = clip else {
            return if release.is_empty() {
                Err("say which bones, faces, place or turn, or what to release".into())
            } else {
                Ok(said("Let go.", Value::Null))
            };
        };
        clip.hold = hold.is_none();
        drive.play(&self.model, clip);
        let text = match hold {
            Some(hold) => format!("Posed, for {hold} seconds."),
            None => "Posed. It stays like this until released.".into(),
        };
        Ok(AvatarReply {
            seconds,
            ..said(text, Value::Null)
        })
    }

    /// What it has been told so far.
    pub(super) fn state(&self) -> Value {
        let idle = &self.alive.idle;
        let (bones, faces) = idle.drive.held();
        let name = |node: &usize| {
            let mut known = self.model.bones.iter();
            let known = known.find(|(_, at)| *at == node).map(|(name, _)| name);
            known.unwrap_or(&self.model.nodes[*node].name)
        };
        json!({
            "motion_plays": idle.drive.plays(),
            "held_bones": bones.iter().map(name).collect::<Vec<_>>(),
            "held_faces": faces,
            "switches": idle.switches.all().collect::<BTreeMap<_, _>>(),
            "hidden_parts": self.alive.look.hidden().len(),
            "eyes": self.eyes,
            "light_color": color_text(&self.light.color),
        })
    }
}

impl AvatarView {
    /// Plays a ready-made motion or a mood from a button.
    pub fn play_ready(&mut self, name: &str) {
        self.feels.asked();
        self.act(name);
    }

    fn act(&mut self, name: &str) {
        let style = self.gestures.style();
        if let Now::Shown(_, shown) = &mut self.now {
            match ready_worn(&shown.model, name, shown.alive.look.hidden()) {
                Ok(clip) => shown.play(clip, style),
                Err(error) => tracing::warn!("cannot play {name}: {error}"),
            }
        }
    }

    /// Begins what a reply makes it feel, when it is time to.
    pub(super) fn act_feelings(&mut self) {
        let Now::Shown(_, shown) = &self.now else {
            return;
        };
        let plays = shown.alive.idle.drive.plays();
        if let Some(name) = self
            .feels
            .now(plays, Instant::now())
            .filter(|_| !self.paused)
        {
            self.act(name);
        }
    }

    /// Ends a motion and lets go of a pose.
    pub fn stand(&mut self) {
        if let Now::Shown(_, shown) = &mut self.now {
            shown.alive.idle.drive.release();
        }
    }

    /// The same before a gesture: folded wings stay folded.
    pub fn stand_still(&mut self) {
        if let Now::Shown(_, shown) = &mut self.now {
            shown.alive.idle.drive.release_body(&shown.model);
        }
    }

    /// Leaves an order for the next frame; it waits while the character loads.
    pub fn order(&mut self, dir: &Path, id: u64, order: AvatarOrder) {
        self.orders.push(Waiting {
            dir: dir.to_path_buf(),
            id,
            order,
        });
    }

    /// Carries out the orders, once there is a character.
    pub(super) fn obey(&mut self, ctx: &egui::Context, wanted: Option<&Source>) {
        if self.orders.is_empty() {
            return;
        }
        self.step(ctx, wanted);
        if self.is_loading() {
            return;
        }
        for waiting in std::mem::take(&mut self.orders) {
            let done = self.obeyed(&waiting.dir, waiting.order);
            let reply = done.unwrap_or_else(|error| AvatarReply {
                error: Some(error),
                ..AvatarReply::default()
            });
            let file = avatar_reply_file(&waiting.dir, waiting.id);
            let temporary = file.with_extension("tmp");
            let written = serde_json::to_vec(&reply)
                .map_err(std::io::Error::from)
                .and_then(|bytes| std::fs::write(&temporary, bytes))
                .and_then(|()| std::fs::rename(&temporary, &file));
            if let Err(error) = written {
                tracing::warn!("cannot answer an avatar order: {error}");
            }
        }
        ctx.request_repaint();
    }

    fn obeyed(&mut self, dir: &Path, order: AvatarOrder) -> Done {
        if let Some(error) = self.error() {
            return Err(format!("The avatar cannot be shown: {error}"));
        }
        let paused = self.paused;
        let Now::Shown(_, shown) = &mut self.now else {
            return Err("No avatar is chosen, or its file is missing.".into());
        };
        match order {
            AvatarOrder::List { what } if what == "motions" => {
                Ok(said("The motions.", motions(dir)))
            }
            AvatarOrder::List { what } => {
                let list = catalog(&shown.model, &shown.alive.look, &what);
                let mut data = list.ok_or_else(|| {
                    let lists = LISTS.join(", ");
                    format!("no list named '{what}'; there are: {lists}, motions")
                })?;
                if what == "summary" {
                    data["motions"] = motions(dir);
                    data["now"] = shown.state();
                    data["switches"] = json!(SWITCHES);
                }
                Ok(said(format!("The {what} of this avatar."), data))
            }
            AvatarOrder::Look(value) => shown.look(read(value)?),
            AvatarOrder::Outfit { outfit } => self.outfit_order(outfit.as_deref()),
            AvatarOrder::Pose { .. } if paused => Err(PAUSED.into()),
            AvatarOrder::Pose {
                step,
                hold,
                release,
            } => shown.pose(step, hold, &release),
            AvatarOrder::Motion(order) => self.motion(dir, order),
        }
    }

    fn motion(&mut self, dir: &Path, order: MotionOrder) -> Done {
        let paused = self.paused;
        let Now::Shown(_, shown) = &mut self.now else {
            return Err("No avatar is chosen.".into());
        };
        let model = Arc::clone(&shown.model);
        let failed = |error: slimllm_core::Error| error.to_string();
        let mut told = Vec::new();
        if let Some(name) = &order.delete {
            avatar_motions::delete(dir, name).map_err(failed)?;
            told.push(format!("Deleted '{name}'."));
        }
        if order.stop {
            shown.alive.idle.drive.stop(&model);
            told.push("Stopped.".into());
        }
        let given = [
            order.play.is_some(),
            !order.steps.is_empty(),
            order.import.is_some(),
        ];
        if given.iter().filter(|given| **given).count() > 1 {
            return Err("send only one of play, steps and import".into());
        }
        let mut clip = None;
        let mut keep: Option<(&str, Vec<u8>)> = None;
        if !order.steps.is_empty() {
            let steps = order
                .steps
                .into_iter()
                .map(read)
                .collect::<Result<_, _>>()?;
            let motion = Moves {
                steps,
                repeat: order.repeat.unwrap_or(false),
                hammer: false,
            };
            clip = Some(motion.clip(&model).map_err(|error| error.to_string())?);
            let bytes = serde_json::to_vec_pretty(&motion).map_err(|error| error.to_string())?;
            keep = Some(("json", bytes));
        } else if let Some(file) = &order.import {
            let (read, bytes) = recorded(file, &model)?;
            clip = Some(read);
            let json = file.extension().is_some_and(|kind| kind == "json");
            keep = Some((if json { "json" } else { "vrma" }, bytes));
        } else if let Some(name) = &order.play {
            clip = match kept(dir, name, &model)? {
                Some(clip) => Some(clip),
                None if READY.contains(&name.as_str()) || FEELINGS.contains(&name.as_str()) => {
                    let hidden = shown.alive.look.hidden();
                    let clip = ready_worn(&model, name, hidden);
                    Some(clip.map_err(|error| error.to_string())?)
                }
                None => {
                    let at = IDS.iter().position(|known| known == name).ok_or_else(|| {
                        let kept = avatar_motions::list(dir);
                        let known = READY.into_iter().chain(FEELINGS).chain(IDS);
                        let known = known.chain(kept.iter().map(String::as_str));
                        let known: Vec<&str> = known.collect();
                        format!("no motion named '{name}'; there are: {}", known.join(", "))
                    })?;
                    if paused {
                        return Err(PAUSED.into());
                    }
                    self.gestures.ask(Some(at));
                    None
                }
            };
            told.push(format!("Playing '{name}'."));
        }
        match (&order.save_as, keep) {
            (Some(name), Some((kind, bytes))) => {
                avatar_motions::save(dir, name, kind, &bytes, order.replace).map_err(failed)?;
                told.push(format!("Kept as '{}'.", name.trim()));
            }
            (Some(_), None) => return Err("save_as needs steps or import".into()),
            _ => {}
        }
        if let Some(mut clip) = clip {
            if paused {
                return Err(PAUSED.into());
            }
            clip.repeat = order.repeat.unwrap_or(clip.repeat);
            let repeats = clip.repeat;
            let style = self.gestures.style();
            self.feels.asked();
            let Now::Shown(_, shown) = &mut self.now else {
                return Err("No avatar is chosen.".into());
            };
            shown.play(clip, style);
            if repeats {
                told.push("It repeats until it is stopped.".into());
            } else if order.play.is_none() {
                told.push("Playing it.".into());
            }
        }
        if told.is_empty() {
            return Err("say what to play, stop, keep or delete".into());
        }
        Ok(said(told.join(" "), motions(dir)))
    }

    /// Before a picture of a tab that is not in front: the character goes on to where it was
    /// told to be.
    pub(super) fn catch_up(&mut self) {
        let unseen = self.lived.is_none_or(|lived| lived.elapsed() > UNSEEN);
        if self.paused || !unseen {
            return;
        }
        let view = self.camera;
        if let Now::Shown(_, shown) = &mut self.now {
            let target = shown.eyes.or(self.look);
            let view = view.view(&shown.bounds, 1.0);
            let target = target.map_or(view.eye, |at| view.in_front(shown.bounds.head, at));
            shown.alive.skip(&shown.model, CATCH_UP, target);
        }
        self.lived = Some(Instant::now());
    }
}

#[path = "avatar_order_look.rs"]
mod look;
pub use look::Light;

#[cfg(test)]
#[path = "avatar_order_tests.rs"]
mod tests;

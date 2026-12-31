//! The Assistant tab's character on screen: loads the chosen file off the window's thread,
//! answers to the mouse, and hands what is seen to `avatar_gl`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use eframe::egui::{self, Rect, Sense};
use eframe::{egui_glow, glow};
use slimllm_avatar::speech::Cue;
use slimllm_avatar::{Bounds, Model, Pose, Reds, Style};

use crate::avatar_alive::{Alive, Mouse};
use crate::avatar_camera::Camera;
use crate::avatar_gl::{Backdrop, Frame, Scene};
use crate::theme;

#[path = "avatar_remote.rs"]
mod remote;
use remote::save_picture;

#[path = "avatar_order.rs"]
mod order;

#[path = "avatar_closet.rs"]
pub(crate) mod closet;

/// The picture `avatar_picture` gets, in pixels.
const PICTURE: [i32; 2] = [512, 768];
const STAGE: &str = "avatar-stage";
/// Moving pictures start again after this many seconds, before the numbers get coarse.
const ROUND: f32 = 3600.0;

/// A character file, and when it or its closet last changed: a new version is loaded again.
pub type Source = (PathBuf, Option<SystemTime>);

pub fn source(path: PathBuf) -> Source {
    let written = slimllm_core::closet::newest(&path);
    (path, written)
}

#[derive(Default)]
pub struct AvatarView {
    pub camera: Camera,
    /// A face to hold (screenshots; moods come in a later stage).
    pub face: Option<String>,
    /// The character stands still.
    pub paused: bool,
    /// It looks at the viewer and not at the mouse.
    pub ignore_mouse: bool,
    /// How the character is lit. Saved.
    pub lighting: crate::avatar_lighting::Lighting,
    /// The wheel of lighting choices is open.
    pub lighting_open: bool,
    /// Where it looks instead of at the mouse (screenshots): see `Mouse::follow`.
    pub look: Option<[f32; 2]>,
    /// What Voice says around now; the mouth follows it.
    pub lips: Vec<Cue>,
    pub mood: slimllm_avatar::Mood,
    /// The background picture of this moment.
    pub(crate) behind: Option<crate::background_show::Behind>,
    pub(crate) mood_try: crate::avatar_mood::MoodTry,
    mouse: Mouse,
    pub gestures: crate::avatar_gestures::Gestures,
    /// What replies make it feel.
    pub(crate) feels: crate::avatar_feel::Feels,
    /// The model that chats in this tab may not move it.
    pub hands_off: bool,
    /// The panel of gesture buttons is open.
    pub gestures_open: bool,
    /// The list of outfits is open.
    pub closet_open: bool,
    /// By avatar, the outfit it was given last, also while that is missing. Saved.
    pub worn: BTreeMap<String, String>,
    /// What a model told it, not done yet.
    orders: Vec<order::Waiting>,
    /// When it last moved on.
    lived: Option<Instant>,
    now: Now,
    /// The camera as last told to MCP: not every step of a drag.
    settled: Camera,
    scene: Arc<Mutex<Scene>>,
    /// Why the graphics card could not draw it.
    drawing: Arc<Mutex<Option<String>>>,
    /// Pictures asked for over MCP: the file to write.
    pictures: Vec<PathBuf>,
}

#[derive(Default)]
enum Now {
    #[default]
    Nothing,
    Loading(Source, Receiver<Result<Shown, String>>),
    Shown(Source, Box<Shown>),
    Failed(Source, String),
}

struct Shown {
    model: Arc<Model>,
    alive: Alive,
    /// How it stands now.
    style: Style,
    reds: Arc<Reds>,
    bounds: Bounds,
    /// See `Model::moves`.
    moves: bool,
    /// The camera at the last step: what changed since is felt as being moved.
    felt: Option<Camera>,
    pub light: order::Light,
    closet: closet::Closet,
    /// Where it was told to look: see `Mouse::follow`.
    eyes: Option<[f32; 2]>,
}

fn backdrop(palette: &theme::Palette) -> Backdrop {
    let part = |color: egui::Color32| {
        [color.r(), color.g(), color.b()].map(|part| f32::from(part) / 255.0)
    };
    Backdrop {
        edge: part(palette.canvas),
        middle: part(palette.backdrop),
    }
}

fn hundredths(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AvatarView {
    /// Starts or finishes loading, so that `wanted` is what is shown.
    pub fn step(&mut self, ctx: &egui::Context, wanted: Option<&Source>) {
        let Some(wanted) = wanted else {
            self.now = Now::Nothing;
            return;
        };
        let have = match &self.now {
            Now::Nothing => None,
            Now::Loading(source, _) | Now::Shown(source, _) | Now::Failed(source, _) => {
                Some(source)
            }
        };
        if have != Some(wanted) {
            let (done, result) = channel();
            let (path, face, wake) = (wanted.0.clone(), self.face.clone(), ctx.clone());
            let style = self.gestures.style();
            *locked(&self.drawing) = None;
            let started = std::thread::Builder::new()
                .name("slimllm-avatar".into())
                .spawn(move || {
                    let _ = done.send(closet::load(&path, face, style));
                    wake.request_repaint();
                });
            self.now = match started {
                Ok(_) => Now::Loading(wanted.clone(), result),
                Err(error) => Now::Failed(wanted.clone(), error.to_string()),
            };
        }
        if let Now::Loading(source, result) = &self.now {
            let source = source.clone();
            match result.try_recv() {
                Ok(Ok(shown)) => {
                    self.now = Now::Shown(source, Box::new(shown));
                    self.dress();
                }
                Ok(Err(error)) => self.now = Now::Failed(source, error),
                // The loader stopped without an answer.
                Err(TryRecvError::Disconnected) => {
                    self.now = Now::Failed(source, "The file is damaged.".into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn frame(&self, shape: f32, backdrop: Backdrop) -> Option<Frame> {
        let Now::Shown(_, shown) = &self.now else {
            return None;
        };
        let mut view = self.camera.view(&shown.bounds, shape);
        if let Some(from) = shown.light.from {
            view.light = self.camera.around() * from;
        }
        Some(Frame {
            model: Arc::clone(&shown.model),
            pose: Arc::clone(&shown.alive.pose),
            weights: Arc::clone(&shown.alive.weights),
            paints: Arc::clone(&shown.alive.paints),
            red: shown.alive.red,
            reds: Arc::clone(&shown.reds),
            hidden: Arc::clone(&shown.alive.hidden),
            extra: Arc::clone(&shown.alive.extra),
            light: shown.light.color,
            lighting: self.lighting,
            shadow: crate::avatar_lighting::lamp_view(
                self.lighting.lamp().unwrap_or(crate::avatar_lighting::LAMP),
                shown.bounds.min,
                shown.bounds.max,
            ),
            view,
            backdrop,
            behind: self.behind.clone(),
            time: if shown.moves {
                shown.alive.clock() % ROUND
            } else {
                0.0
            },
        })
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.now, Now::Loading(..))
    }

    /// Why it cannot be shown, in words for the user.
    pub fn error(&self) -> Option<String> {
        match &self.now {
            Now::Failed(_, error) => Some(error.clone()),
            _ => locked(&self.drawing).clone(),
        }
    }

    /// Moves the character on, and asks for the next picture. Only called while the tab is
    /// drawn, so a hidden or minimised window costs nothing.
    fn live(&mut self, ui: &egui::Ui, stage: Rect) {
        self.act_feelings();
        let Now::Shown(_, shown) = &mut self.now else {
            return;
        };
        let style = self.gestures.style();
        if shown.style != style {
            shown.style = style;
            let pose = Pose::standing(&shown.model, style);
            shown.alive.idle.stand(&shown.model, pose);
        }
        let shape = stage.width() / stage.height();
        let view = self.camera.view(&shown.bounds, shape);
        let now = Instant::now();
        self.lived = Some(now);
        let mouse = self
            .mouse
            .follow(ui.input(|i| i.pointer.latest_pos()), stage, now);
        let target = self.look.or(shown.eyes);
        let target = target.or(mouse.filter(|_| !self.ignore_mouse));
        let target = target.map_or(view.eye, |at| view.in_front(shown.bounds.head, at));
        let before = shown.felt.replace(self.camera);
        if let Some(before) = before.filter(|before| !self.paused && *before != self.camera) {
            let head = shown.bounds.head;
            shown
                .alive
                .push(self.camera.moved(&before, &view, head, shape));
        }
        self.mood_try.wear(ui, &mut shown.alive, self.mood, now);
        self.gestures.perform(&mut shown.alive, self.paused);
        if self.paused {
            shown.alive.hold(&shown.model, target);
        } else {
            let wait = shown.alive.step(&shown.model, now, target, &self.lips);
            ui.ctx().request_repaint_after(wait);
        }
    }

    /// Turns or slides the character with a drag; also one that began on the lighting wheel.
    pub(crate) fn dragged(&mut self, mouse: &egui::Response, stage: Rect) {
        let by = mouse.drag_delta();
        if mouse.dragged_by(egui::PointerButton::Secondary) {
            let part = by / (stage.size() * 0.5);
            self.camera.slide([part.x, -part.y]);
        } else if mouse.dragged() {
            self.camera.drag(by.x, by.y);
        }
    }

    /// Draws the character in `stage` and follows the mouse there; false when there is
    /// nothing to draw.
    pub fn show(&mut self, ui: &egui::Ui, stage: Rect) -> bool {
        if !stage.is_positive() || self.error().is_some() {
            return false;
        }
        self.live(ui, stage);
        let shape = stage.width() / stage.height();
        let Some(frame) = self.frame(shape, backdrop(&theme::colors(ui))) else {
            return false;
        };
        let mouse = ui.interact(stage, stage_id(), Sense::click_and_drag());
        let before = self.camera;
        self.dragged(&mouse, stage);
        if mouse.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            self.camera.wheel(scroll);
            self.camera.set(None, None, Some(self.camera.zoom * pinch));
        }
        if mouse.double_clicked() {
            self.camera = Camera::default();
        }
        if self.camera != before {
            ui.ctx().request_repaint();
        } else if !mouse.dragged() {
            self.settled = self.camera;
        }
        let (scene, failed) = (Arc::clone(&self.scene), Arc::clone(&self.drawing));
        let wake = ui.ctx().clone();
        let paint = move |info: egui::PaintCallbackInfo, painter: &egui_glow::Painter| {
            let area = info.viewport_in_pixels();
            let size = [area.width_px, area.height_px];
            let window = painter.intermediate_fbo();
            if let Err(error) = locked(&scene).paint(painter.gl(), &frame, size, window) {
                tracing::error!("cannot draw the avatar: {error}");
                *locked(&failed) = Some("The graphics card could not draw this avatar.".into());
                wake.request_repaint();
            }
        };
        ui.painter()
            .with_clip_rect(stage)
            .add(egui::Shape::Callback(egui::PaintCallback {
                rect: stage,
                callback: Arc::new(egui_glow::CallbackFn::new(paint)),
            }));
        true
    }

    /// Work that needs no drawn tab: pictures for MCP, and giving the graphics card's memory
    /// back when no character is chosen. `gl` is the window's own context.
    pub fn background(
        &mut self,
        ctx: &egui::Context,
        gl: Option<&glow::Context>,
        wanted: Option<&Source>,
        palette: &theme::Palette,
    ) {
        self.obey(ctx, wanted);
        let Some(gl) = gl else { return };
        if wanted.is_none() {
            let mut scene = locked(&self.scene);
            if !scene.is_empty() {
                scene.clear(gl);
            }
        }
        if self.pictures.is_empty() {
            return;
        }
        self.step(ctx, wanted);
        if self.is_loading() {
            return;
        }
        self.catch_up();
        let shape = PICTURE[0] as f32 / PICTURE[1] as f32;
        let made = match (self.error(), self.frame(shape, backdrop(palette))) {
            (Some(error), _) => Err(error),
            (None, None) => Err("No avatar is chosen, or its file is missing.".into()),
            (None, Some(frame)) => locked(&self.scene).picture(gl, &frame, PICTURE),
        };
        for file in self.pictures.drain(..) {
            let saved = made.clone().and_then(|pixels| save_picture(&file, &pixels));
            if let Err(error) = saved
                && let Err(error) = std::fs::write(file.with_extension("txt"), error)
            {
                tracing::warn!("cannot answer avatar_picture: {error}");
            }
        }
    }

    pub fn want_picture(&mut self, file: PathBuf) {
        self.pictures.push(file);
    }
}

impl crate::state::GuiState {
    pub(crate) fn draw_avatar_pictures(&mut self, ctx: &egui::Context, gl: Option<&glow::Context>) {
        let palette = theme::palette(ctx.global_style().visuals.dark_mode);
        if !self.avatar_view.pictures.is_empty() {
            // Another tab may be in front, where nobody else moves the background on.
            let (behind, wait) = self.avatar.background.step(std::time::Instant::now());
            self.avatar_view.behind = behind;
            if self.avatar.background.reading() {
                ctx.request_repaint_after(wait.unwrap_or_default());
                return;
            }
        }
        self.avatar_view
            .background(ctx, gl, self.avatar.source(), &palette);
    }
}

pub fn stage_id() -> egui::Id {
    egui::Id::unique(STAGE)
}

#[cfg(test)]
#[path = "avatar_state_tests.rs"]
pub(crate) mod tests;

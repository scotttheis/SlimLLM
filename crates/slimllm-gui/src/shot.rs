//! Screenshots taken by the window itself (tasks 8.12 and 8.17). Outside capture tools
//! (PrintWindow, screen copies) gave black frames or the wrong size on this PC (the project plan
//! Section 9), so the app reads its own rendered pixels instead. Only active when
//! `SLIMLLM_GUI_SHOT=<file.png|bmp>` is set:
//!
//! - `SLIMLLM_GUI_SHOT_RIBBON=chat|view|help` opens that ribbon tab first;
//! - `SLIMLLM_GUI_SHOT_CHAT=<chat id>` opens that saved chat first;
//! - `SLIMLLM_GUI_SHOT_WINDOW=keys|about|personalities` opens that window or section;
//! - `SLIMLLM_GUI_SHOT_INPUT=<text>` puts that text in the message box (spelling shots);
//! - `SLIMLLM_GUI_SHOT_TOOL=audio|chat|images|assistant` selects that tool;
//! - `SLIMLLM_GUI_SHOT_IMAGES_DEMO=true` fills Images with demo turns and pictures (temp folder);
//! - `SLIMLLM_GUI_SHOT_IMAGES_MENU=true` opens Images' Tools menu;
//! - `SLIMLLM_GUI_SHOT_IMAGES_LIST=menu|rename|delete|clear` shows that part of the list;
//! - `SLIMLLM_GUI_SHOT_IMAGES_LOAD=true` presses Load in Images (the real model, the real card);
//! - `SLIMLLM_GUI_SHOT_AUDIO_TAB=book|generate|narrators|export|tools|view|help` opens its tab;
//! - `SLIMLLM_GUI_SHOT_AUDIO_MODAL=true` opens the GPU confirmation modal;
//! - `SLIMLLM_GUI_SHOT_AUDIO_BOOK_SAMPLE=true` opens a disposable 12-line sample book;
//! - `SLIMLLM_GUI_SHOT_AUDIO_DEMO=generate|export|narrators|words` seeds Audio examples;
//! - `SLIMLLM_GUI_SHOT_DELAY_MS` waits this long before the picture (default 2500);
//! - `SLIMLLM_GUI_SIZE=<w>x<h>` (read by `run`) sets the window size in points.
//!
//! After saving, the window closes the normal way (so `on_exit` still runs). PNG and BMP
//! are written with std only (no image crate).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

#[cfg(feature = "audio")]
use crate::audio_state::{AudioRibbonTab, ConfirmUnload};
use crate::chats::ChatsAction;
use crate::ribbon::RibbonTab;
use crate::state::{Action, GuiState};
use crate::tool::Tool;

#[derive(Debug, PartialEq)]
pub struct ShotPlan {
    pub path: PathBuf,
    pub ribbon: Option<RibbonTab>,
    pub chat: Option<String>,
    pub delay: Duration,
    /// `SLIMLLM_GUI_SHOT_WINDOW=keys|about|personalities` opens that window or section.
    pub window: Option<String>,
    /// `SLIMLLM_GUI_SHOT_INPUT=<text>` puts that text in the message box.
    pub input: Option<String>,
    pub tool: Option<Tool>,
    /// `SLIMLLM_GUI_SHOT_IMAGES_DEMO=true`: Images with a finished and a running turn.
    pub images_demo: bool,
    /// `SLIMLLM_GUI_SHOT_IMAGES_LOAD=true`: press Images' Load first.
    pub images_load: bool,
    /// `SLIMLLM_GUI_SHOT_IMAGES_MENU=true`: Images' Tools menu open.
    pub images_menu: bool,
    /// `SLIMLLM_GUI_SHOT_IMAGES_LIST=menu|rename|delete|clear`: the Pictures list's row
    /// menu or rename box, or a window that asks before deleting.
    pub images_list: Option<String>,
    #[cfg(feature = "audio")]
    pub audio_tab: Option<AudioRibbonTab>,
    #[cfg(feature = "audio")]
    pub audio_modal: bool,
    #[cfg(feature = "audio")]
    pub audio_book_sample: bool,
    #[cfg(feature = "audio")]
    pub audio_demo: Option<AudioShotDemo>,
    /// `SLIMLLM_GUI_SHOT_VOICE=demo`: the Voice section on, listening, with sample voices.
    #[cfg(feature = "voice")]
    pub voice_demo: bool,
    /// `SLIMLLM_GUI_SHOT_UPDATE=true`: the "newer version" card, with an example offer.
    pub update_demo: bool,
}

#[cfg(feature = "audio")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioShotDemo {
    Generate,
    Export,
    Narrators,
    Words,
}

impl ShotPlan {
    /// Reads the plan through `var` (the environment in the app, a map in tests).
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let path = var("SLIMLLM_GUI_SHOT").filter(|p| !p.trim().is_empty())?;
        let ribbon = var("SLIMLLM_GUI_SHOT_RIBBON").and_then(|name| {
            match name.trim().to_ascii_lowercase().as_str() {
                "view" => Some(RibbonTab::View),
                "help" => Some(RibbonTab::Help),
                _ => None,
            }
        });
        let chat = var("SLIMLLM_GUI_SHOT_CHAT").filter(|id| !id.trim().is_empty());
        let delay = var("SLIMLLM_GUI_SHOT_DELAY_MS")
            .and_then(|ms| ms.trim().parse().ok())
            .map_or(Duration::from_millis(2500), Duration::from_millis);
        let window = var("SLIMLLM_GUI_SHOT_WINDOW")
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| matches!(w.as_str(), "keys" | "about" | "personalities"));
        Some(Self {
            path: PathBuf::from(path),
            ribbon,
            chat,
            delay,
            window,
            input: var("SLIMLLM_GUI_SHOT_INPUT").filter(|text| !text.is_empty()),
            tool: var("SLIMLLM_GUI_SHOT_TOOL").and_then(|tool| {
                match tool.trim().to_ascii_lowercase().as_str() {
                    #[cfg(feature = "audio")]
                    "audio" => Some(Tool::Audio),
                    "chat" => Some(Tool::Chat),
                    "images" => Some(Tool::Images),
                    "assistant" => Some(Tool::Assistant),
                    _ => None,
                }
            }),
            images_load: var("SLIMLLM_GUI_SHOT_IMAGES_LOAD")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true")),
            images_menu: var("SLIMLLM_GUI_SHOT_IMAGES_MENU")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true")),
            images_list: var("SLIMLLM_GUI_SHOT_IMAGES_LIST"),
            images_demo: var("SLIMLLM_GUI_SHOT_IMAGES_DEMO").is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            }),
            #[cfg(feature = "audio")]
            audio_tab: var("SLIMLLM_GUI_SHOT_AUDIO_TAB").and_then(|tab| {
                match tab.trim().to_ascii_lowercase().as_str() {
                    "tools" => Some(AudioRibbonTab::Tools),
                    "view" => Some(AudioRibbonTab::View),
                    "help" => Some(AudioRibbonTab::Help),
                    _ => None,
                }
            }),
            #[cfg(feature = "audio")]
            audio_modal: var("SLIMLLM_GUI_SHOT_AUDIO_MODAL").is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            }),
            #[cfg(feature = "audio")]
            audio_book_sample: var("SLIMLLM_GUI_SHOT_AUDIO_BOOK_SAMPLE").is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            }),
            #[cfg(feature = "audio")]
            audio_demo: var("SLIMLLM_GUI_SHOT_AUDIO_DEMO").and_then(|demo| {
                match demo.trim().to_ascii_lowercase().as_str() {
                    "generate" => Some(AudioShotDemo::Generate),
                    "export" => Some(AudioShotDemo::Export),
                    "narrators" => Some(AudioShotDemo::Narrators),
                    "words" => Some(AudioShotDemo::Words),
                    _ => None,
                }
            }),
            #[cfg(feature = "voice")]
            voice_demo: var("SLIMLLM_GUI_SHOT_VOICE")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("demo")),
            update_demo: var("SLIMLLM_GUI_SHOT_UPDATE").is_some(),
        })
    }
}

/// `SLIMLLM_GUI_SIZE=<w>x<h>` as a window size in points.
pub fn size_from(value: Option<String>) -> Option<[f32; 2]> {
    let value = value?;
    let (w, h) = value.trim().split_once(['x', 'X'])?;
    let size = [w.trim().parse().ok()?, h.trim().parse().ok()?];
    (size[0] >= 200.0 && size[1] >= 200.0).then_some(size)
}

/// A running capture: set up, wait, ask for the pixels, close when saved.
pub struct Shot {
    plan: ShotPlan,
    started: Option<Instant>,
    requested: bool,
    /// Filled by the screenshot callback: the save result.
    saved: Arc<Mutex<Option<Result<(), String>>>>,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        ShotPlan::from_vars(|name| std::env::var(name).ok()).map(|plan| Self {
            plan,
            started: None,
            requested: false,
            saved: Arc::default(),
        })
    }

    /// Called once per frame before drawing. Returns an action to perform (open the chat).
    pub fn frame(&mut self, ctx: &egui::Context, state: &mut GuiState) -> Option<Action> {
        ctx.request_repaint_after(Duration::from_millis(100));
        let Some(started) = self.started else {
            self.started = Some(Instant::now());
            state.ribbon.open = self.plan.ribbon;
            match self.plan.window.as_deref() {
                Some("keys") => state.ribbon.help = Some(crate::ribbon::HelpPage::Keys),
                Some("about") => state.ribbon.help = Some(crate::ribbon::HelpPage::About),
                Some("personalities") => state.preset_window = Some(Default::default()),
                _ => {}
            }
            if let Some(text) = &self.plan.input {
                state.input.clone_from(text);
            }
            #[cfg(feature = "voice")]
            if self.plan.voice_demo {
                crate::voice_state::install_demo(state);
            }
            if let Some(tool) = self.plan.tool {
                state.select_tool(tool);
            }
            state.image.open_tools = self.plan.images_menu;
            if self.plan.update_demo {
                state
                    .update
                    .on_reply(crate::update_ui::UpdateReply::example());
            }
            if self.plan.images_demo {
                let dir = std::env::temp_dir().join("slimllm-shot-images-demo");
                if let Err(error) = crate::shot_images::install(state, &dir) {
                    tracing::error!("images demo failed: {error}");
                }
                state.select_tool(Tool::Images);
                if let Some(part) = &self.plan.images_list {
                    crate::shot_images::show_list(state, part);
                }
            }
            #[cfg(feature = "audio")]
            // Tools and View are dropdowns that close on their own; only Help has a window.
            if self.plan.audio_tab == Some(AudioRibbonTab::Help) {
                state.audio.help_open = true;
            }
            #[cfg(feature = "audio")]
            if let Some(demo) = self.plan.audio_demo {
                state.audio.enabled = true;
                state.select_tool(Tool::Audio);
                match demo {
                    AudioShotDemo::Generate => {
                        crate::audio_book_sample::install_generate_preview(state);
                    }
                    AudioShotDemo::Export => {
                        crate::audio_book_sample::install_export_preview(state);
                    }
                    AudioShotDemo::Narrators => {
                        crate::audio_book_sample::install_narrator_manager_preview(state);
                    }
                    AudioShotDemo::Words => {
                        crate::audio_book_sample::install_word_replacer_preview(state);
                    }
                }
            }
            #[cfg(feature = "audio")]
            if self.plan.audio_book_sample && self.plan.audio_demo.is_none() {
                state.audio.enabled = true;
                state.select_tool(Tool::Audio);
                crate::audio_book_sample::install(state);
            }
            #[cfg(feature = "audio")]
            if self.plan.audio_modal && state.tool == Tool::Audio {
                let audio_model = state
                    .audio
                    .selected_model
                    .clone()
                    .or_else(|| state.audio.models.first().map(|model| model.id.clone()))
                    .unwrap_or_else(|| "Audio model".into());
                let chat_model = state
                    .model_list
                    .models
                    .iter()
                    .find(|model| matches!(model.status.as_deref(), Some("loaded" | "loading")))
                    .map(|model| model.id.clone())
                    .or_else(|| state.settings.model.clone())
                    .unwrap_or_else(|| "Chat model".into());
                state.audio.confirm_modal = Some(ConfirmUnload {
                    audio_model,
                    chat_model,
                    dont_ask_again: false,
                });
            }
            if self.plan.images_load {
                return Some(Action::Image(crate::image_state::ImageAction::Load));
            }
            return self
                .plan
                .chat
                .clone()
                .map(|id| Action::Chats(ChatsAction::Open(id)));
        };
        if let Some(result) = self.saved.lock().ok().and_then(|mut s| s.take()) {
            match result {
                Ok(()) => tracing::info!("screenshot saved to {}", self.plan.path.display()),
                Err(error) => tracing::error!("screenshot failed: {error}"),
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return None;
        }
        if !self.requested && started.elapsed() >= self.plan.delay {
            self.requested = true;
            let path = self.plan.path.clone();
            let saved = Arc::clone(&self.saved);
            let wake = ctx.clone();
            ctx.request_screenshot(move |image| {
                let result = write_image(&path, &image).map_err(|e| e.to_string());
                if let Ok(mut slot) = saved.lock() {
                    *slot = Some(result);
                }
                wake.request_repaint();
            });
        }
        None
    }

    /// Keeps the seeded sample hover visible while the screenshot app waits for capture.
    pub fn after_frame(&self, state: &mut GuiState) {
        if self.plan.images_demo {
            // The demo is a picture of the screen, not of first-run setup or a missing model.
            state.setup.hidden = true;
            state.image.notice = None;
            state.image.error = None;
        }
        #[cfg(feature = "audio")]
        if self.plan.audio_book_sample || self.plan.audio_demo.is_some() {
            state.audio.book.set_hovered_row(Some("7".into()));
        }
        #[cfg(not(feature = "audio"))]
        let _ = state;
    }
}

fn write_image(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("bmp") => write_bmp(path, image),
        Some("png") => crate::shot_png::write(path, image),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "screenshot path must end in .png or .bmp",
        )),
    }
}

/// Writes `image` as a 24-bit bottom-up BMP.
pub fn write_bmp(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let bytes = bmp_bytes(image);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&bytes)?;
    file.flush()
}

fn bmp_bytes(image: &egui::ColorImage) -> Vec<u8> {
    let [width, height] = image.size;
    let row = (width * 3).div_ceil(4) * 4;
    let data_len = row * height;
    let header_len = 14 + 40;
    let mut out = Vec::with_capacity(header_len + data_len);
    let u32le = |out: &mut Vec<u8>, v: usize| {
        out.extend_from_slice(&u32::try_from(v).unwrap_or(u32::MAX).to_le_bytes());
    };
    out.extend_from_slice(b"BM");
    u32le(&mut out, header_len + data_len);
    u32le(&mut out, 0);
    u32le(&mut out, header_len);
    u32le(&mut out, 40);
    u32le(&mut out, width);
    u32le(&mut out, height);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    u32le(&mut out, 0); // no compression
    u32le(&mut out, data_len);
    u32le(&mut out, 2835); // 72 dpi
    u32le(&mut out, 2835);
    u32le(&mut out, 0);
    u32le(&mut out, 0);
    for y in (0..height).rev() {
        let start = out.len();
        for pixel in &image.pixels[y * width..(y + 1) * width] {
            out.extend_from_slice(&[pixel.b(), pixel.g(), pixel.r()]);
        }
        out.resize(start + row, 0);
    }
    out
}

#[cfg(test)]
#[path = "shot_tests.rs"]
mod tests;

//! The eframe application: one frame, saved window settings and shutdown.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

pub(super) struct GuiApp {
    pub(super) state: GuiState,
    pub(super) backend: Backend,
    pub(super) data_dir: PathBuf,
    /// Settings as last written, so the file is only rewritten when something changed.
    pub(super) saved_prefs: prefs::Prefs,
    /// What was last told to MCP about this window.
    pub(super) link: window_link::WindowLink,
    /// Set by `SLIMLLM_GUI_SHOT`: the window saves a picture of itself and closes.
    pub(super) shot: Option<shot::Shot>,
    /// The theme last given to the native title bar.
    pub(super) window_dark: Option<bool>,
    /// Middle-click scrolling.
    pub(super) autoscroll: wheel_scroll::AutoScroll,
    /// Set when an update was put in place: `run` starts the new version after closing.
    pub(super) restart: Arc<AtomicBool>,
    #[cfg(feature = "voice")]
    pub(super) voice: Option<voice_backend::VoiceBackend>,
}

impl GuiApp {
    /// Events from the voice runtime (a heard sentence may become a request), then the
    /// pauses the window wants, then the commands queued so far.
    #[cfg(feature = "voice")]
    fn voice_frame(&mut self) -> Vec<state::Action> {
        let Some(voice) = self.voice.as_mut() else {
            return Vec::new();
        };
        let mut actions = voice.poll(&mut self.state);
        actions.extend(self.state.voice_get_step());
        self.state.sync_voice_pauses();
        voice.flush(&mut self.state);
        actions
    }

    #[cfg(feature = "voice")]
    fn voice_flush(&mut self) {
        if let Some(voice) = self.voice.as_mut() {
            self.state.sync_voice_pauses();
            voice.flush(&mut self.state);
        }
    }

    /// The window as it is now. While the mouse is down (a resize in progress) the last saved
    /// size stays, so the file is written once, not on every frame of a drag. A maximized
    /// window keeps the size it had before.
    fn window_prefs(&self, ctx: &egui::Context) -> Option<prefs::WindowPrefs> {
        let before = self.saved_prefs.window;
        let (inner, maximized, dragging) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect,
                v.maximized.unwrap_or(false),
                i.pointer.any_down(),
            )
        });
        if dragging {
            return before;
        }
        match (inner, maximized, before) {
            (_, true, Some(old)) => Some(prefs::WindowPrefs {
                maximized: true,
                ..old
            }),
            (Some(rect), false, _) => Some(prefs::WindowPrefs {
                width: rect.width().round(),
                height: rect.height().round(),
                maximized: false,
            }),
            (Some(rect), true, None) => Some(prefs::WindowPrefs {
                width: rect.width().round(),
                height: rect.height().round(),
                maximized: true,
            }),
            _ => before,
        }
        .and_then(|w| w.usable())
        // A minimized window reports a tiny size; keep the last good one.
        .or(before)
    }

    /// What MCP asked of the window. Handled here, not while drawing, so a minimized
    /// window does it too.
    fn mcp_requests(&mut self, ctx: &egui::Context) {
        let dir = &self.data_dir;
        // Resets asked for over MCP (`reset_pane_widths`).
        let asked = slimllm_core::panes::take_reset_requests(dir);
        self.state.pane_reset.extend(asked);
        let mut actions = Vec::new();
        if let Some(view) = slimllm_core::panes::take_view_request(dir) {
            actions.extend(prefs::apply_view(&view, &mut self.state, ctx));
        }
        if let Some(switch) = slimllm_core::chat_tools::take_switch_request(dir) {
            actions.extend(self.state.switch_anonymous(switch));
            self.state.apply_switch(switch);
        }
        for request in slimllm_core::window::take_requests(dir) {
            match request {
                slimllm_core::window::Request::AvatarPicture { id } => {
                    let file = slimllm_core::window::avatar_picture_file(dir, id);
                    self.state.avatar_view.want_picture(file);
                }
                slimllm_core::window::Request::AvatarOrder { id, order } => {
                    self.state.avatar_view.order(dir, id, order);
                }
                request => actions.extend(self.state.apply_window_request(request)),
            }
        }
        for action in actions {
            self.backend.perform(&mut self.state, action);
        }
        #[cfg(feature = "voice")]
        self.voice_flush();
    }

    fn save_prefs(&mut self, ctx: &egui::Context) {
        // A screenshot run forces a theme, a tool and demo data; none of that is the user's
        // choice, so it must never overwrite their saved settings.
        if self.shot.is_some() {
            return;
        }
        let mut now = prefs::Prefs::capture(&self.state, ctx);
        now.window = self.window_prefs(ctx);
        if now != self.saved_prefs {
            now.save(&self.data_dir);
            self.saved_prefs = now;
        }
    }
}

impl eframe::App for GuiApp {
    /// Also runs while the window is hidden, so a minimized app still keeps the engine up.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.backend.poll(&mut self.state);
        if let Some(after) = self.backend.engine_tick(&mut self.state) {
            ctx.request_repaint_after(after);
        }
        if self.shot.is_none()
            && let Some(after) = self.backend.idle_tick(&mut self.state)
        {
            ctx.request_repaint_after(after);
        }
        if let Some(after) = self.backend.image_queue_tick(&mut self.state) {
            ctx.request_repaint_after(after);
        }
        // A screenshot run leaves them.
        if self.shot.is_none() {
            self.mcp_requests(ctx);
            self.link.publish(&self.state, &self.data_dir);
        }
        let gl = frame.gl().map(AsRef::as_ref);
        self.state.draw_avatar_pictures(ctx, gl);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let allowed = !image_preview::is_open(ctx);
        self.autoscroll.input(ctx, raw, allowed);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        theme::sync_window_theme(ui.ctx(), &mut self.window_dark);
        self.backend.poll(&mut self.state);
        #[cfg(feature = "voice")]
        let voice_actions = self.voice_frame();
        let track_idle_models = self.shot.is_none()
            && (self.state.follows_chat_model() || self.state.idle_watched_model().is_some());
        if let Some(after) = self.backend.tick(&mut self.state, track_idle_models) {
            ui.ctx().request_repaint_after(after);
        }
        if let Some(shot) = self.shot.as_mut()
            && let Some(action) = shot.frame(ui.ctx(), &mut self.state)
        {
            self.backend.perform(&mut self.state, action);
        }
        // Resets asked for over MCP (`reset_pane_widths`); a screenshot run leaves them.
        let actions = view::draw(ui, &mut self.state);
        self.autoscroll.draw(ui.ctx());
        #[cfg(feature = "voice")]
        self.voice_flush();
        if let Some(shot) = self.shot.as_ref() {
            shot.after_frame(&mut self.state);
        }
        #[cfg(feature = "voice")]
        for action in voice_actions {
            self.backend.perform(&mut self.state, action);
        }
        for action in actions {
            self.backend.perform(&mut self.state, action);
        }
        if self.state.update.phase == update_ui::Phase::Installed
            && !self.restart.swap(true, Ordering::SeqCst)
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.backend.save(&mut self.state);
        self.backend.measure_context(&mut self.state);
        self.save_prefs(ui.ctx());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Voice stops first: its workers are joined before the answer or MCP shut down.
        #[cfg(feature = "voice")]
        if let Some(voice) = self.voice.as_mut() {
            voice.shutdown();
        }
        self.backend.shutdown(&mut self.state);
        // Free the video memory when the app runs the engine on this PC. A screenshot run never
        // does: the models it would unload are in use by the person's own window.
        if self.shot.is_none()
            && self.state.own_engine
            && backend::exit::is_local(&self.state.settings.base_url)
        {
            let unloaded = self.backend.unload_loaded();
            tracing::info!("unloaded on exit: {unloaded:?}");
        }
        // Then stop the engine itself, so nothing is left running or holding memory.
        if self.state.engine.managed
            && let Some(stop) = self.backend.engine.stop_hook.clone()
            && let Err(error) = stop()
        {
            tracing::warn!("cannot stop the engine on exit: {error}");
        }
        self.backend.shutdown_mcp();
        if self.shot.is_none() {
            slimllm_core::window::remove_state(&self.data_dir);
        }
    }
}

/// Opens the window and returns when it is closed. Must run on the main thread (the window
/// system requires it); background work runs on `runtime`.
pub fn run(
    settings: ClientSettings,
    paths: &AppPaths,
    options: GuiOptions,
    runtime: tokio::runtime::Handle,
) -> Result<()> {
    let chats_dir = paths.chats_dir();
    let chats_folder = chats_dir.clone();
    let data_dir = paths.data_dir().to_path_buf();
    let presets_path = paths.chat_presets_file();
    let engine_log = paths.logs_dir().join("llama-server.log");
    let lease_paths = paths.clone();
    let vram_paths = paths.clone();
    let update_work = backend::update::UpdateWork {
        feed: options.update_feed.clone(),
        staging: data_dir.join("update"),
    };
    // Taken before an update can rename the file.
    let program = std::env::current_exe().ok();
    let restart = Arc::new(AtomicBool::new(false));
    let restart_asked = restart.clone();
    // `SLIMLLM_GUI_SIZE=<w>x<h>` gives screenshots a fixed size (shot.rs).
    // Otherwise the window opens the way it was closed last time.
    let remembered = prefs::Prefs::load(&data_dir)
        .window
        .and_then(|w| w.usable());
    let size = shot::size_from(std::env::var("SLIMLLM_GUI_SIZE").ok())
        .or(remembered.map(|w| [w.width, w.height]))
        .unwrap_or([960.0, 680.0]);
    let maximized =
        remembered.is_some_and(|w| w.maximized) && std::env::var("SLIMLLM_GUI_SIZE").is_err();
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SlimLLM")
            .with_app_id("slimllm")
            .with_inner_size(size)
            .with_maximized(maximized)
            .with_min_inner_size([480.0, 320.0])
            .with_icon(std::sync::Arc::new(app_icon::icon())),
        ..Default::default()
    };
    let shown = eframe::run_native(
        "SlimLLM",
        native,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let wake = Arc::new(move || ctx.request_repaint());
            let store = Box::new(JsonChatStore::new(chats_dir));
            let mut backend = Backend::new(runtime.clone(), &settings, wake.clone(), store)?;
            let mut state = GuiState::new(settings);
            let setup = backend_mcp::McpSetup {
                entries: options.entries.clone(),
                logs_dir: options.logs_dir.clone(),
                max_tool_rounds: options.max_tool_rounds,
            };
            backend.start_mcp(&mut state, &setup);
            backend.presets_path = Some(presets_path.clone());
            backend.search_key_file = Some(data_dir.join(slimllm_core::secret::TAVILY_KEY_FILE));
            backend.searxng_url = options.searxng_url.clone();
            backend.free_search_off = !options.free_search;
            backend.models_folder_hook = options.change_models_folder.clone();
            backend.models_folder = options.models_folder.clone();
            state.own_engine = options.own_engine;
            backend.engine.hook = options.start_engine.clone();
            backend.engine.stop_hook = options.stop_engine.clone();
            backend.engine.engine_log = engine_log;
            backend.engine.lease_held = Arc::new(move || audio_lease::read(&lease_paths).is_some());
            backend.open_cli_hook = options.open_cli.clone();
            backend.release_all_hook = options.release_all.clone();
            // Only the engine on this PC is the app's to install, as it is the app's to start.
            if backend::exit::is_local(&state.settings.base_url) {
                state.setup.available = options.setup.is_some();
                backend.setup.loader = options.setup.clone();
                backend.hub.config_path = options.config_path.clone();
                backend.setup_check();
            }
            state.can_open_cli = options.open_cli.is_some();
            state.load_chat_tools(data_dir.clone(), options.work_dir.clone());
            state.can_change_models_folder = options.change_models_folder.is_some();
            state.load_presets(&presets_path);
            let newcomer = packaged_avatars(&data_dir);
            state.avatar.open(&data_dir);
            #[cfg(feature = "audio")]
            if let Some(audio) = &options.audio {
                state.avatar.background.ffmpeg = audio.config.ffmpeg.clone();
            }
            state.load_export_prefs(&data_dir);
            state.load_favorites(&data_dir);
            state.spelling = spell_ui::Spelling::load_in_background(
                data_dir.join(slimllm_core::spell::USER_WORDS_FILE),
                wake.clone(),
            );
            state.ribbon.data_dir = Some(data_dir.clone());
            state.idle = idle_unload::IdleUnload::open(&data_dir);
            state.vram = vram_watch::VramWatch::start(vram_paths, wake.clone());
            state.ribbon.chats_dir = Some(chats_folder);
            if let Some(image) = options.image {
                match image_backend::ImageBackend::new(runtime.clone(), backend.tx.clone(), image) {
                    Ok(image) => backend.set_image_backend(image, &mut state),
                    Err(error) => tracing::warn!("Images is off: {error}"),
                }
            }
            #[cfg(feature = "audio")]
            if let Some(audio) = options.audio {
                backend.set_audio_backend(
                    audio_backend::AudioBackend::new(runtime, backend.tx.clone(), audio),
                    &mut state,
                );
            }
            // Last session's theme, model and open panels (the env override still wins).
            let saved = prefs::Prefs::load(&data_dir);
            saved.apply(&mut state, &cc.egui_ctx);
            if let Some(name) = newcomer.filter(|_| state.avatar.chosen.is_none()) {
                // Kiana, the one avatar in the download, is a woman.
                let casts = &mut state.avatar_view.gestures.casts;
                casts.entry(name.clone()).or_insert("female".into());
                state.avatar.choose(Some(name));
            }
            backend.refresh_image_ready(&mut state);
            theme::apply_preference(&cc.egui_ctx);
            wheel_scroll::follow_system_speed(&cc.egui_ctx);
            #[cfg(feature = "voice")]
            let voice = options.voice.map(|voice_options| {
                let backend = voice_backend::VoiceBackend::new(voice_options, wake.clone());
                backend.setup_state(&mut state);
                backend
            });
            let shot = shot::Shot::from_env();
            if shot.is_none() {
                window_link::watch(data_dir.clone(), wake.clone());
            }
            backend.updates = update_work;
            state.ribbon.updates_on = !backend.updates.feed.is_empty();
            // A screenshot run never goes looking.
            if shot.is_none() {
                backend.check_for_update();
            }
            // Only an engine on this PC is ours to start; a screenshot run starts nothing.
            state.engine.managed = shot.is_none()
                && backend::keeper::manages(
                    &state.settings.base_url,
                    options.start_engine.is_some(),
                );
            // Screenshot runs use seeded/local data and must not fetch the remote model list.
            if shot.is_none() {
                backend.perform(&mut state, state::Action::FetchModels);
                backend.start_hub(&mut state);
            }
            backend.perform(&mut state, state::Action::Chats(chats::ChatsAction::List));
            Ok(Box::new(GuiApp {
                state,
                backend,
                data_dir,
                saved_prefs: saved,
                link: Default::default(),
                shot,
                window_dark: None,
                autoscroll: Default::default(),
                restart,
                #[cfg(feature = "voice")]
                voice,
            }))
        }),
    );
    shown.map_err(|error| Error::Message(format!("the window failed: {error}")))?;
    // After `on_exit`, so the old window has stopped the engine before the new one starts it.
    if restart_asked.load(Ordering::SeqCst)
        && let Some(program) = program
    {
        let args = std::env::args_os().skip(1);
        let mut command = slimllm_core::updates::restart_command(&program, args);
        slimllm_core::engine::process::hide_std(&mut command);
        command.spawn().map_err(|error| {
            Error::Message(format!(
                "updated; open SlimLLM again (cannot restart it: {error})"
            ))
        })?;
    }
    Ok(())
}

/// Puts the download's avatars in the person's folder; the one to show to somebody new.
fn packaged_avatars(data_dir: &std::path::Path) -> Option<String> {
    let packaged = slimllm_core::avatars::packaged_dir()?;
    slimllm_core::avatars::add_packaged(data_dir, &packaged)
        .inspect_err(|error| tracing::warn!("the avatars of the download were not added: {error}"))
        .ok()?
}

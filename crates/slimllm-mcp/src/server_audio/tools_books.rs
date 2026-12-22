//! Audio MCP tools: models, books and import.

use super::*;

#[tool_router(router = audio_books_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "List ready speech models that Audio can use. Favorites (favorite_model) come first. Audio generation loads the selected model on demand. A GPU model takes the shared GPU lease, pausing Chat and API clients until generation stops.",
        annotations(
            title = "List Audio models",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_list_models(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let mut models = runtime.models(&self.ctx.config);
        let names =
            slimllm_audio::builtin::ModelNames::load(self.ctx.paths.data_dir()).unwrap_or_default();
        let favorites = slimllm_core::favorites::Favorites::load(self.ctx.paths.data_dir());
        let kind = slimllm_core::favorites::FavoriteKind::Audio;
        favorites.sort(kind, &mut models, |model| &model.id);
        tool_data(
            models
                .iter()
                .map(|model| {
                    json!({
                        "id": model.id,
                        "name": names.display(&model.id),
                        "favorite": favorites.is_favorite(kind, &model.id),
                        "engine": model.engine,
                        "approx_vram_mb": model.approx_vram_mb,
                        "ready": true
                    })
                })
                .collect::<Vec<_>>(),
        )
    }

    #[tool(
        description = "List saved Audio books in [audio] books_dir.",
        annotations(
            title = "List Audio books",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_list_books(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.books(&self.ctx.config, &self.ctx.paths).await {
            Ok(books) => tool_data(
                books
                    .iter()
                    .map(|book| json!({"name": book.name, "path": book.path}))
                    .collect::<Vec<_>>(),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "List saved narrator settings, including engine, voice, speed, pitch, style, color and accent/gender tags. Narrator edits change local settings; ask the user before changing them.",
        annotations(
            title = "List Audio narrators",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_list_narrators(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        runtime
            .seed_builtin_narrators(&self.ctx.config, &self.ctx.paths)
            .await;
        match runtime.narrators(&self.ctx.paths).await {
            Ok(narrators) => tool_data(
                narrators
                    .iter()
                    .map(|narrator| {
                        json!({
                            "name": narrator.name,
                            "engine": narrator.engine,
                            "voice": narrator.voice,
                            "speed": narrator.speed,
                            "pitch_semitones": narrator.pitch_semitones,
                            "style": narrator.style,
                            "color": narrator.color,
                            "accent": narrator.accent,
                            "gender": narrator.gender,
                        })
                    })
                    .collect::<Vec<_>>(),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Create an unsaved Audio book from supplied text. This creates a private working copy; call audio_save_book to write it to [audio] books_dir. Ask the user before saving or generating speech. Split may be sentence or paragraph. Pauses are milliseconds and at most 60000.",
        annotations(
            title = "Create Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_create_book(
        &self,
        Parameters(params): Parameters<AudioCreateBookParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let result = create_settings(
            params.split.as_deref(),
            params.pause_line_ms,
            params.pause_sentence_ms,
        )
        .map(|settings| (settings, params));
        let (settings, params) = match result {
            Ok(value) => value,
            Err(error) => return tool_error(error),
        };
        match runtime
            .create_book(
                &self.ctx.paths,
                &params.name,
                params.text,
                settings,
                params.narrator,
            )
            .await
        {
            Ok(book) => tool_success("Created the Audio book as an unsaved working copy.", book),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Create a private Audio book from supplied clipboard HTML or plain text. HTML block structure is retained; head, script and style content is omitted. Plain text is the fallback if HTML has no readable text. Ask before replacing the current working book or saving or generating speech.",
        annotations(
            title = "Paste Audio text",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_paste_text(
        &self,
        Parameters(params): Parameters<AudioPasteTextParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let text = slimllm_audio::paste::paste_to_text(
            params.html.as_deref(),
            params.text.as_deref().unwrap_or_default(),
        );
        if text.trim().is_empty() {
            return tool_error("Provide non-empty HTML or plain text.");
        }
        let settings = match create_settings(
            params.split.as_deref(),
            params.pause_line_ms,
            params.pause_sentence_ms,
        ) {
            Ok(settings) => settings,
            Err(error) => return tool_error(error),
        };
        match runtime
            .create_book(
                &self.ctx.paths,
                &params.name,
                text,
                settings,
                params.narrator,
            )
            .await
        {
            Ok(book) => tool_success(
                "Pasted the supplied content into a private Audio book working copy.",
                book,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Import a user-selected local .txt or .epub file into a new private Audio book session. This reads the given file and creates no saved book until audio_save_book is called. Ask the user before reading a local file or generating speech.",
        annotations(
            title = "Import Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_import_file(
        &self,
        Parameters(params): Parameters<AudioImportBookParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        // The book's text is returned by audio_get_book: never SlimLLM's keys or tokens.
        if let Err(error) = self.ctx.refuse_secret(&params.path) {
            return tool_error(error);
        }
        let settings = match create_settings(
            params.split.as_deref(),
            params.pause_line_ms,
            params.pause_sentence_ms,
        ) {
            Ok(settings) => settings,
            Err(error) => return tool_error(error),
        };
        match runtime
            .import_book(
                &self.ctx.paths,
                &params.name,
                &params.path,
                settings,
                params.narrator,
            )
            .await
        {
            Ok(book) => tool_success(
                "Imported the file into a private Audio book working copy.",
                book,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Open a saved Audio book from [audio] books_dir into a private working copy. Existing saved audio is preserved until the user saves changes.",
        annotations(
            title = "Open Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_open_book(
        &self,
        Parameters(params): Parameters<AudioBookParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .open_book(&self.ctx.config, &self.ctx.paths, &params.name)
            .await
        {
            Ok(book) => tool_success(
                "Opened the saved Audio book as a private working copy.",
                book,
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Save the active Audio working copy atomically into [audio] books_dir/<book name>. Ask the user before writing to saved book data.",
        annotations(
            title = "Save Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_save_book(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.save_book(&self.ctx.config, &self.ctx.paths).await {
            Ok(path) => tool_success(
                format!("Saved Audio book to {path}.").as_str(),
                json!({"path": path}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Discard the open unsaved Audio book working copy. Any previously saved book remains unchanged. Ask the user before discarding unsaved book content.",
        annotations(
            title = "Clear Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_clear_book(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.clear_book(&self.ctx.paths).await {
            Ok(name) => tool_success(
                format!("Discarded the open Audio working copy '{name}'."),
                json!({"discarded_book": name}),
            ),
            Err(error) => tool_error(error),
        }
    }
}

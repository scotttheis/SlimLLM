//! Audio MCP tools: book editing and Word Replacer.

use super::*;

#[tool_router(router = audio_edit_router, vis = "pub(super)")]
impl SlimServer {
    #[tool(
        description = "Read the open Audio book's name, settings and ordered lines, including each line's ID, text, narrator and generated status.",
        annotations(
            title = "Get Audio book",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_get_book(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.book_details().await {
            Ok(book) => tool_data(book),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Edit one line in the open Audio book. If text changes, completed audio becomes stale and must be regenerated. Ask the user before editing the book.",
        annotations(
            title = "Edit Audio line",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_edit_line_text(
        &self,
        Parameters(params): Parameters<AudioEditLineParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime
            .edit_line_text(&self.ctx.paths, &params.line_id, params.text)
            .await
        {
            Ok(result) => tool_success("Updated the Audio line text.", result),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Rename the open Audio book working copy. The new name is written to the saved-book folder only when audio_save_book is called; saving under a new name keeps any previous saved folder. Ask the user before renaming or saving.",
        annotations(
            title = "Rename Audio book",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_rename_book(
        &self,
        Parameters(params): Parameters<AudioRenameBookParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.rename_book(&self.ctx.paths, params.name).await {
            Ok(result) => tool_success("Renamed the open Audio book working copy.", result),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Clear generated status and remove the session WAV files for completed, stale or failed lines in the open Audio book. Ask the user before deleting generated audio.",
        annotations(
            title = "Clear generated Audio",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_clear_generated(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.clear_generated(&self.ctx.paths).await {
            Ok(changed) => tool_success(
                format!("Cleared generated audio for {changed} line(s)."),
                json!({"changed": changed}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "List saved Audio Word Replacer rule-list names.",
        annotations(
            title = "List Audio word lists",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_list_word_lists(&self) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.list_word_lists(&self.ctx.paths).await {
            Ok(names) => tool_data(names),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Load a named Audio Word Replacer list. Rules are returned in application order.",
        annotations(
            title = "Load Audio word list",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_load_word_list(
        &self,
        Parameters(params): Parameters<AudioWordListParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        match runtime.load_word_list(&self.ctx.paths, &params.name).await {
            Ok(rules) => tool_data(rules),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Save an ordered Audio Word Replacer rule list under [data_dir]/audio/word_lists. This writes local settings; ask the user before saving.",
        annotations(
            title = "Save Audio word list",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_save_word_list(
        &self,
        Parameters(params): Parameters<AudioSaveWordListParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let rules: Vec<_> = params.rules.into_iter().map(WordRule::from).collect();
        match runtime
            .save_word_list(&self.ctx.paths, &params.name, &rules)
            .await
        {
            Ok(()) => tool_success(
                format!("Saved Audio word list '{}'.", params.name),
                json!({"name": params.name, "rules": rules.len()}),
            ),
            Err(error) => tool_error(error),
        }
    }

    #[tool(
        description = "Apply the ordered Audio Word Replacer rules to every line in the open book. Changed text marks completed audio stale. Ask the user before changing book text.",
        annotations(
            title = "Apply Audio word rules",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn audio_apply_word_rules(
        &self,
        Parameters(params): Parameters<AudioApplyWordRulesParams>,
    ) -> CallToolResult {
        let Some(runtime) = &self.audio else {
            return tool_error("Audio MCP support is unavailable in this build.");
        };
        let rules: Vec<_> = params.rules.into_iter().map(WordRule::from).collect();
        match runtime.apply_word_rules(&self.ctx.paths, &rules).await {
            Ok(changed) => tool_success(
                format!("Applied Audio word rules to {} line(s).", changed.len()),
                json!({"changed_line_ids": changed}),
            ),
            Err(error) => tool_error(error),
        }
    }
}

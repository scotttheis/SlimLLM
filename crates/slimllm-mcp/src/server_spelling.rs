//! Spell checking over MCP (Rule 17; user request 2026-12-01): the same checker and word
//! list the desktop app's message and edit boxes use (`slimllm_core::spell`). The dictionary
//! is loaded on the first call.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::spell::{Speller, USER_WORDS_FILE};

use crate::server::SlimServer;

/// Longest text one spell_check call reads.
const MAX_TEXT_CHARS: usize = 200_000;
const MAX_SUGGESTIONS: usize = 10;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SpellCheckParams {
    /// The text to check (at most 200000 characters).
    pub text: String,
    /// Suggestions per misspelled word (default 5, at most 10; 0 for none).
    pub max_suggestions: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SpellingWordParams {
    /// One word to accept from now on, e.g. a name or a project word.
    pub word: String,
}

fn error(message: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_string())])
}

fn success(message: impl Into<String>, value: serde_json::Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
    result.structured_content = Some(value);
    result
}

impl SlimServer {
    fn speller(&self) -> &Speller {
        self.spelling
            .get_or_init(|| Speller::system(Some(&self.ctx.paths.data_dir().join(USER_WORDS_FILE))))
    }
}

#[tool_router(router = spelling_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Check the spelling of a text and suggest corrections with the computer's Windows spelling checker (the bundled US English dictionary where there is none) plus the words the user added, the same check as the desktop app's chat boxes; use it rather than judging spelling yourself, so the user's own words count. Returns each misspelled word with its character offsets (`start`, `end`, counted in Unicode characters) and suggestions. Code in backticks, links, paths, numbers and words like GPU or SlimLLM are not checked.",
        annotations(
            title = "Check spelling",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn spell_check(
        &self,
        Parameters(params): Parameters<SpellCheckParams>,
    ) -> CallToolResult {
        if params.text.chars().count() > MAX_TEXT_CHARS {
            return error(format!(
                "The text is longer than {MAX_TEXT_CHARS} characters."
            ));
        }
        let max = params.max_suggestions.unwrap_or(5).min(MAX_SUGGESTIONS);
        let speller = self.speller();
        let text = &params.text;
        let found: Vec<serde_json::Value> = speller
            .check(text)
            .into_iter()
            .map(|m| {
                let start = text[..m.start].chars().count();
                let suggestions = if max == 0 {
                    Vec::new()
                } else {
                    speller.suggest(&m.word, max)
                };
                json!({
                    "word": m.word,
                    "start": start,
                    "end": start + m.word.chars().count(),
                    "suggestions": suggestions,
                })
            })
            .collect();
        let message = match found.len() {
            0 => "No spelling mistakes found.".to_owned(),
            1 => "1 misspelled word.".to_owned(),
            n => format!("{n} misspelled words."),
        };
        success(message, json!({"count": found.len(), "misspelled": found}))
    }

    #[tool(
        description = "Add a word to the user's spelling dictionary so it is never marked again, in the desktop app and in spell_check (saved in spelling_words.txt in SlimLLM's data folder). Ask the user first.",
        annotations(
            title = "Add word to dictionary",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn add_spelling_word(
        &self,
        Parameters(params): Parameters<SpellingWordParams>,
    ) -> CallToolResult {
        match self.speller().add_word(&params.word) {
            Ok(true) => success(
                format!("Added '{}' to the dictionary.", params.word.trim()),
                json!({"word": params.word.trim(), "added": true}),
            ),
            Ok(false) => success(
                format!("'{}' is already accepted.", params.word.trim()),
                json!({"word": params.word.trim(), "added": false}),
            ),
            Err(e) => error(e),
        }
    }
}

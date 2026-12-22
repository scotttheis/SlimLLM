//! Audio MCP runtime: opening, editing and saving the Audio book.

use super::*;

impl AudioRuntime {
    pub(crate) async fn create_book(
        &self,
        paths: &AppPaths,
        name: &str,
        text: String,
        settings: BookSettings,
        narrator: Option<String>,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        let mut state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = Session::from_text(name, text, settings, narrator)
            .map_err(|error| error.to_string())?;
        let value = book_summary(session.book());
        state.session = Some(Arc::new(StdMutex::new(session)));
        state.last_gpu_message = None;
        Ok(value)
    }

    pub(crate) async fn import_book(
        &self,
        paths: &AppPaths,
        name: &str,
        input: &Path,
        settings: BookSettings,
        narrator: Option<String>,
    ) -> Result<Value, String> {
        let extension = input
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        let text = if extension.eq_ignore_ascii_case("txt") {
            slimllm_audio::import_txt::read_text_file(input).map_err(|error| error.to_string())?
        } else if extension.eq_ignore_ascii_case("epub") {
            slimllm_audio::import_epub::read_epub(input)
                .map_err(|error| error.to_string())?
                .text
        } else {
            return Err("Choose a .txt or .epub input file.".into());
        };
        self.create_book(paths, name, text, settings, narrator)
            .await
    }

    pub(crate) async fn open_book(
        &self,
        config: &Config,
        paths: &AppPaths,
        name: &str,
    ) -> Result<Value, String> {
        if !valid_book_name(name) {
            return Err(format!("Invalid saved book name '{name}'."));
        }
        self.finish_terminal(paths).await;
        let mut state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let folder = config.audio.resolve_books_dir(paths.data_dir()).join(name);
        // Without this, an unknown name surfaced as a folder error that did not name the
        // book (found by 14.2 part c).
        if !folder.join("book.json").is_file() {
            return Err(format!(
                "No saved Audio book named '{name}'; see audio_list_books."
            ));
        }
        let session = Session::open(&folder).map_err(|error| error.to_string())?;
        let value = book_summary(session.book());
        state.session = Some(Arc::new(StdMutex::new(session)));
        Ok(value)
    }

    pub(crate) async fn save_book(
        &self,
        config: &Config,
        paths: &AppPaths,
    ) -> Result<String, String> {
        self.finish_terminal(paths).await;
        let state = self.state.lock().await;
        if state.starting || state.worker.as_ref().is_some_and(WorkerHandle::is_busy) {
            return Err(busy_message(&state, "saving"));
        }
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let path = session
            .save(paths.data_dir(), &config.audio)
            .map_err(|error| error.to_string())?;
        Ok(path.display().to_string())
    }

    pub(crate) async fn clear_book(&self, paths: &AppPaths) -> Result<String, String> {
        self.finish_terminal(paths).await;
        let mut state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let name = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?
            .book()
            .name
            .clone();
        state.session = None;
        Ok(name)
    }

    pub(crate) async fn book_details(&self) -> Result<Value, String> {
        let state = self.state.lock().await;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let book = session.book();
        Ok(json!({
            "name": book.name,
            "settings": book.settings,
            "lines": book.lines.iter().map(|line| json!({
                "id": line.id,
                "text": line.text,
                "status": line.status,
                "narrator": line.narrator,
                "duration": line.duration,
                "failure": line.failure,
            })).collect::<Vec<_>>(),
        }))
    }

    pub(crate) async fn edit_line_text(
        &self,
        paths: &AppPaths,
        line_id: &str,
        text: String,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let mut session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let changed = session
            .book()
            .lines
            .iter()
            .find(|line| line.id == line_id)
            .ok_or_else(|| format!("Audio line '{line_id}' was not found."))?
            .text
            != text;
        session
            .edit_line_text(line_id, text)
            .map_err(|error| error.to_string())?;
        let line = session
            .book()
            .lines
            .iter()
            .find(|line| line.id == line_id)
            .expect("edited line was validated above");
        Ok(json!({"line_id": line_id, "changed": changed, "status": line.status}))
    }

    pub(crate) async fn rename_book(
        &self,
        paths: &AppPaths,
        name: String,
    ) -> Result<Value, String> {
        self.finish_terminal(paths).await;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let mut session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        session
            .rename_book(name)
            .map_err(|error| error.to_string())?;
        Ok(json!({"name": session.book().name}))
    }

    pub(crate) async fn clear_generated(&self, paths: &AppPaths) -> Result<usize, String> {
        self.finish_terminal(paths).await;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?
            .clear_generated()
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn list_word_lists(&self, paths: &AppPaths) -> Result<Vec<String>, String> {
        words::list_names(paths.data_dir()).map_err(|error| error.to_string())
    }

    pub(crate) async fn load_word_list(
        &self,
        paths: &AppPaths,
        name: &str,
    ) -> Result<Vec<WordRule>, String> {
        words::load_list(paths.data_dir(), name).map_err(|error| error.to_string())
    }

    pub(crate) async fn save_word_list(
        &self,
        paths: &AppPaths,
        name: &str,
        rules: &[WordRule],
    ) -> Result<(), String> {
        words::save_list(paths.data_dir(), name, rules).map_err(|error| error.to_string())
    }

    pub(crate) async fn apply_word_rules(
        &self,
        paths: &AppPaths,
        rules: &[WordRule],
    ) -> Result<Vec<String>, String> {
        self.finish_terminal(paths).await;
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?
            .apply_word_rules(rules)
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn set_narrator(
        &self,
        paths: &AppPaths,
        name: Option<&str>,
        line_ids: Option<Vec<String>>,
    ) -> Result<usize, String> {
        self.finish_terminal(paths).await;
        let store = if name.is_some() {
            Some(self.narrator_store(paths.data_dir()).await?)
        } else {
            None
        };
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        if let Some(name) = name {
            let store = store.as_ref().expect("narrator store loaded above");
            let exists = store
                .read()
                .map_err(|_| "The narrator store is locked.".to_owned())?
                .get(name)
                .is_some();
            if !exists {
                return Err(format!("Narrator '{name}' was not found."));
            }
        }
        let mut session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let ids = match line_ids {
            Some(ids) if ids.is_empty() => return Err("line_ids cannot be empty.".into()),
            Some(ids) => ids,
            None => session
                .book()
                .lines
                .iter()
                .map(|line| line.id.clone())
                .collect(),
        };
        if let Some(id) = ids.iter().find(|id| {
            !session
                .book()
                .lines
                .iter()
                .any(|line| line.id.as_str() == id.as_str())
        }) {
            return Err(format!("Audio line '{id}' was not found."));
        }
        let mut changed = 0;
        for id in ids {
            let before = session
                .book()
                .lines
                .iter()
                .find(|line| line.id == id)
                .ok_or_else(|| format!("Audio line '{id}' was not found."))?
                .narrator
                .clone();
            if before.as_deref() != name {
                session
                    .set_line_narrator(&id, name.map(ToOwned::to_owned))
                    .map_err(|error| error.to_string())?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub(crate) async fn set_pauses(
        &self,
        paths: &AppPaths,
        line_ms: Option<u32>,
        sentence_ms: Option<u32>,
    ) -> Result<BookSettings, String> {
        self.finish_terminal(paths).await;
        if line_ms.is_some_and(|value| value > MAX_PAUSE_MS)
            || sentence_ms.is_some_and(|value| value > MAX_PAUSE_MS)
        {
            return Err(format!(
                "Pauses must be between 0 and {MAX_PAUSE_MS} milliseconds."
            ));
        }
        let state = self.state.lock().await;
        ensure_book_can_change(&state)?;
        let session = state
            .session
            .as_ref()
            .ok_or_else(|| "No Audio book is open.".to_owned())?;
        let mut session = session
            .lock()
            .map_err(|_| "The Audio book is locked.".to_owned())?;
        let mut settings = session.book().settings.clone();
        if let Some(value) = line_ms {
            settings.pause_line_ms = value;
        }
        if let Some(value) = sentence_ms {
            settings.pause_sentence_ms = value;
        }
        session
            .set_settings(settings.clone())
            .map_err(|error| error.to_string())?;
        Ok(settings)
    }
}

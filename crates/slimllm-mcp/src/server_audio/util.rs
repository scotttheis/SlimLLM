//! Audio MCP helpers: output validation, parsing and tool replies.

use super::*;

pub(super) fn device_name(device: Device) -> &'static str {
    match device {
        Device::Cpu => "cpu",
        Device::Gpu => "gpu",
    }
}

pub(super) fn audio_say_voice(
    voice: Option<String>,
    clip: Option<PathBuf>,
    transcript: Option<String>,
    prompt: Option<PathBuf>,
) -> Result<VoiceRef, String> {
    if transcript.is_some() && clip.is_none() {
        return Err("transcript can only be used with clip.".into());
    }
    match (voice, clip, prompt) {
        (Some(name), None, None) => Ok(VoiceRef::Preset(name)),
        (None, Some(wav), None) => Ok(VoiceRef::Clip { wav, transcript }),
        (None, None, Some(path)) => Ok(VoiceRef::Prompt(path)),
        _ => Err("Give exactly one of voice, clip or prompt.".into()),
    }
}

pub(super) fn validate_say_output(output: &Path, overwrite: bool) -> Result<(), String> {
    if !output.is_absolute() {
        return Err(
            "Give a full output path (for example C:/Audio/line.wav); a bare file name would \
             land in an unpredictable folder."
                .into(),
        );
    }
    if !output
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
    {
        return Err("Direct Audio speech output must have a .wav extension.".into());
    }
    if output.file_name().is_none() || output.is_dir() {
        return Err("Choose a WAV file path, not a folder.".into());
    }
    if output.exists() && !overwrite {
        return Err(format!(
            "The output '{}' already exists; set overwrite=true only after approving replacement.",
            output.display()
        ));
    }
    Ok(())
}

pub(super) fn write_say_wav(
    output: &Path,
    sample_rate: u32,
    samples: &[f32],
    overwrite: bool,
) -> Result<(), String> {
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|error| {
        format!(
            "Could not create WAV output folder '{}': {error}",
            parent.display()
        )
    })?;
    if output.exists() && !overwrite {
        return Err(format!(
            "The output '{}' already exists; set overwrite=true only after approving replacement.",
            output.display()
        ));
    }
    let temporary = reserve_say_temp(parent, output)?;
    if let Err(error) = slimllm_audio::wavio::write_wav(&temporary, sample_rate, samples) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    if output.exists() && !overwrite {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "The output '{}' appeared while speech was being generated; it was left unchanged.",
            output.display()
        ));
    }
    if let Err(error) = std::fs::rename(&temporary, output) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!(
            "Could not save WAV '{}': {error}",
            output.display()
        ));
    }
    Ok(())
}

pub(super) fn reserve_say_temp(parent: &Path, output: &Path) -> Result<PathBuf, String> {
    let file_name = output
        .file_name()
        .map_or_else(|| "speech.wav".into(), |name| name.to_string_lossy());
    for _ in 0..128 {
        let sequence = NEXT_SAY_TEMP.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{file_name}.{}.{}.tmp",
            std::process::id(),
            sequence
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                drop(file);
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "Could not reserve a temporary WAV beside '{}': {error}",
                    output.display()
                ));
            }
        }
    }
    Err(format!(
        "Could not find a temporary WAV name beside '{}'.",
        output.display()
    ))
}

pub(super) fn book_summary(book: &Book) -> Value {
    json!({"name": book.name, "lines": book.lines.len(), "pause_line_ms": book.settings.pause_line_ms, "pause_sentence_ms": book.settings.pause_sentence_ms})
}

pub(super) fn book_status(book: &Book) -> Value {
    let count = |status| {
        book.lines
            .iter()
            .filter(|line| line.status == status)
            .count()
    };
    json!({
        "name": book.name,
        "lines": book.lines.len(),
        "done": count(LineStatus::Done),
        "stale": count(LineStatus::Stale),
        "failed": count(LineStatus::Failed),
        "pending": count(LineStatus::None),
        "pause_line_ms": book.settings.pause_line_ms,
        "pause_sentence_ms": book.settings.pause_sentence_ms,
        "line_ids": book.lines.iter().map(|line| line.id.clone()).collect::<Vec<_>>(),
    })
}

pub(super) fn export_format(
    output: &Path,
    requested: Option<&str>,
    configured: ExportFormat,
) -> Result<ExportFormat, String> {
    let selected = match requested.map(str::to_ascii_lowercase).as_deref() {
        Some("mp3") => ExportFormat::Mp3,
        Some("m4b") => ExportFormat::M4b,
        Some(other) => {
            return Err(format!(
                "Unsupported Audio export format '{other}'. Use mp3 or m4b."
            ));
        }
        None => match output.extension().and_then(|value| value.to_str()) {
            Some(extension) if extension.eq_ignore_ascii_case("mp3") => ExportFormat::Mp3,
            Some(extension) if extension.eq_ignore_ascii_case("m4b") => ExportFormat::M4b,
            _ => configured,
        },
    };
    let extension = output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    if !extension.eq_ignore_ascii_case(format_name(selected)) {
        return Err(format!(
            "The output extension must match the selected {} format.",
            format_name(selected)
        ));
    }
    Ok(selected)
}

pub(super) fn format_name(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Mp3 => "mp3",
        ExportFormat::M4b => "m4b",
    }
}

pub(super) fn validate_export_path(
    output: &Path,
    working_dir: &Path,
    overwrite: bool,
) -> Result<(), String> {
    if output.as_os_str().is_empty() || output.file_name().is_none() {
        return Err("Choose a complete output file path.".into());
    }
    if !output.is_absolute() {
        return Err(
            "Give a full export path (for example C:/Audio/book.mp3); a bare file name would \
             land in an unpredictable folder."
                .into(),
        );
    }
    let absolute = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(output)
    };
    let working = std::fs::canonicalize(working_dir).map_err(|error| error.to_string())?;
    let parent = absolute
        .parent()
        .ok_or_else(|| "Output path has no parent folder.".to_owned())?;
    let canonical_parent = if parent.exists() {
        std::fs::canonicalize(parent).map_err(|error| error.to_string())?
    } else {
        parent.to_path_buf()
    };
    let resolved = canonical_parent.join(absolute.file_name().expect("checked file name"));
    if resolved.starts_with(&working) {
        return Err("Audio export cannot replace a file inside the active book session.".into());
    }
    if resolved.exists() && !overwrite {
        return Err(format!(
            "'{}' already exists; set overwrite=true only after approval.",
            resolved.display()
        ));
    }
    Ok(())
}

pub(super) fn parse_split(mode: Option<&str>) -> Result<SplitMode, String> {
    match mode.unwrap_or("sentence").to_ascii_lowercase().as_str() {
        "sentence" => Ok(SplitMode::Sentence),
        "paragraph" => Ok(SplitMode::Paragraph),
        other => Err(format!(
            "Unsupported split mode '{other}'. Use sentence or paragraph."
        )),
    }
}

pub(super) fn parse_accent_tag(value: &str) -> Result<AccentTag, String> {
    match value.to_ascii_lowercase().as_str() {
        "us" => Ok(AccentTag::Us),
        "uk" => Ok(AccentTag::Uk),
        "other" => Ok(AccentTag::Other),
        other => Err(format!(
            "Unsupported narrator accent '{other}'. Use us, uk or other."
        )),
    }
}

/// `None` means the default, `auto`.
pub(super) fn parse_clone_mode(
    value: Option<&str>,
) -> Result<slimllm_audio::narrators::ClipCloneMode, String> {
    let Some(value) = value else {
        return Ok(slimllm_audio::narrators::ClipCloneMode::Auto);
    };
    slimllm_audio::narrators::ClipCloneMode::parse(value)
        .ok_or_else(|| format!("Unsupported clone_mode '{value}'. Use auto, xvector or icl."))
}

pub(super) fn parse_gender_tag(value: &str) -> Result<GenderTag, String> {
    match value.to_ascii_lowercase().as_str() {
        "m" => Ok(GenderTag::Male),
        "f" => Ok(GenderTag::Female),
        "other" => Ok(GenderTag::Other),
        other => Err(format!(
            "Unsupported narrator gender '{other}'. Use m, f or other."
        )),
    }
}

pub(super) fn tool_data(value: impl serde::Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

pub(super) fn tool_error(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

pub(super) fn tool_success(
    message: impl Into<String>,
    value: impl serde::Serialize,
) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
    result.structured_content = serde_json::to_value(value).ok();
    result
}

//! Turns a message into the engine request and the stored turn (the image design notes
//! "What a message means"). Blocking: the worker calls it in `spawn_blocking`.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{ImageDecoder, ImageReader};

use crate::api::{Request, Size};
use crate::error::{ImageError, Result};
use crate::memory::{message, story};
use crate::ops_types::SendRequest;
use crate::picture::{MAX_BYTES, read_reference, read_reference_bytes};
use crate::seed::new_seed;
use crate::size::{EditBase, check_given, edit_size, new_size};
use crate::store::Store;
use crate::store_types::{Conversation, Input, Turn, TurnKind, TurnStatus, next_turn_id};

pub struct Prepared {
    pub request: Request,
    pub turn: Turn,
    /// Source files to copy into the conversation, in the order of the `Attached` inputs.
    pub attachments: Vec<PathBuf>,
    /// Retry: the turn this one takes the place of; its picture is deleted.
    pub replaces: Option<String>,
}

fn bad(text: &str) -> ImageError {
    ImageError::BadRequest(text.to_string())
}

/// Dimensions after the EXIF turn, without decoding the pixels.
fn upright_dimensions(path: &Path) -> Result<(u32, u32)> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let broken = |reason: &str| ImageError::BadPicture {
        name: name.clone(),
        reason: reason.to_string(),
    };
    let len = std::fs::metadata(path)
        .map_err(|_| broken("cannot be read"))?
        .len();
    if len > MAX_BYTES {
        return Err(broken("too big"));
    }
    let bytes = std::fs::read(path).map_err(|_| broken("cannot be read"))?;
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| broken("not a PNG, JPEG or WebP picture"))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| broken("not a PNG, JPEG or WebP picture"))?;
    let (w, h) = decoder.dimensions();
    let turned = decoder.orientation().map_err(|_| broken("damaged"))?;
    use image::metadata::Orientation as O;
    let sideways = matches!(
        turned,
        O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH
    );
    Ok(if sideways { (h, w) } else { (w, h) })
}

fn attached_file(turn: &str, n: usize, path: &Path) -> (String, String) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("bin")
        .to_ascii_lowercase();
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("picture")
        .to_string();
    (format!("attached/{turn}-{n}.{ext}"), name)
}

fn turn_id(conversation: Option<&Conversation>) -> String {
    conversation.map_or_else(|| "t0001".to_string(), next_turn_id)
}

/// The finished picture of `id`: (size, file name inside the conversation).
fn result_of<'a>(c: &'a Conversation, id: &str) -> Result<&'a Turn> {
    c.turns
        .iter()
        .find(|t| t.id == id && t.status == TurnStatus::Done && t.result.is_some())
        .ok_or_else(|| bad("That picture is not available to edit."))
}

fn too_many(has_result: bool) -> ImageError {
    if has_result {
        bad("Add at most 2 pictures to one message.")
    } else {
        bad("Add at most 3 pictures to the first message.")
    }
}

/// What to read for each reference, besides the attachments.
struct Base {
    id: String,
    size: Size,
    path: PathBuf,
}

fn find_base(
    store: &Store,
    conversation: Option<&Conversation>,
    base: Option<&str>,
) -> Result<Option<Base>> {
    let Some(c) = conversation else {
        return if base.is_some() {
            Err(bad("That picture is not available to edit."))
        } else {
            Ok(None)
        };
    };
    let turn = match base {
        Some(id) => result_of(c, id)?,
        None => match c.latest_result() {
            Some(t) => t,
            None => return Ok(None),
        },
    };
    let turn = c.source_of(turn);
    let Some(result) = turn.result.as_ref() else {
        return Err(bad("That picture is not available to edit."));
    };
    Ok(Some(Base {
        id: turn.id.clone(),
        size: turn.size,
        path: store.picture_path(&c.id, &result.file)?,
    }))
}

pub(crate) struct Plan {
    pub(crate) kind: TurnKind,
    pub(crate) size: Size,
}

fn build(
    prompt: &str,
    given: Option<Size>,
    base: Option<Base>,
    attach: &[PathBuf],
    conversation: Option<&Conversation>,
) -> Result<Prepared> {
    let memory = match (&base, conversation) {
        (Some(b), Some(c)) => story(c, &b.id),
        _ => Vec::new(),
    };
    let used = conversation
        .map(Conversation::used_seeds)
        .unwrap_or_default();
    let id = turn_id(conversation);
    let plan = match (&base, attach.first()) {
        (None, None) => Plan {
            kind: TurnKind::Create,
            size: new_size(given, prompt),
        },
        (Some(b), _) => Plan {
            kind: TurnKind::Edit,
            size: edit_size(given, prompt, EditBase::Result(b.size)),
        },
        (None, Some(first)) => {
            let (w, h) = upright_dimensions(first)?;
            Plan {
                kind: TurnKind::Edit,
                size: edit_size(given, prompt, EditBase::Attached { w, h }),
            }
        }
    };
    let mut refs = Vec::new();
    let mut inputs = Vec::new();
    if let Some(b) = &base {
        refs.push(read_reference(&b.path, plan.size)?);
        inputs.push(Input::Turn { turn: b.id.clone() });
    }
    for (i, path) in attach.iter().enumerate() {
        refs.push(read_reference(path, plan.size)?);
        let (file, name) = attached_file(&id, i + 1, path);
        inputs.push(Input::Attached { file, name });
    }
    let seed = new_seed(&used);
    let words = Words { prompt, memory };
    Ok(finish(words, id, plan, refs, inputs, seed, attach))
}

/// What the person wrote, and the earlier prompts that go with it.
pub(crate) struct Words<'a> {
    pub(crate) prompt: &'a str,
    pub(crate) memory: Vec<String>,
}

pub(crate) fn finish(
    words: Words<'_>,
    id: String,
    plan: Plan,
    refs: Vec<crate::api::RefPicture>,
    inputs: Vec<Input>,
    seed: u32,
    attach: &[PathBuf],
) -> Prepared {
    let Words { prompt, memory } = words;
    let text = message(&memory, prompt);
    let sent = (text != prompt).then(|| text.clone());
    Prepared {
        request: Request {
            prompt: text,
            refs,
            size: plan.size,
            seed,
        },
        turn: Turn {
            id,
            kind: plan.kind,
            prompt: prompt.to_string(),
            created: slimllm_core::chats::now(),
            inputs,
            size: plan.size,
            status: TurnStatus::Running,
            error: None,
            result: None,
            made_with: None,
            memory,
            sent,
            copy: None,
        },
        attachments: attach.to_vec(),
        replaces: None,
    }
}

/// A message becomes a request and a running turn.
pub fn prepare_job(
    store: &Store,
    send: &SendRequest,
    conversation: Option<&Conversation>,
) -> Result<Prepared> {
    let prompt = send.prompt.trim();
    if prompt.is_empty() {
        return Err(bad("Write what the picture should show."));
    }
    let base = if send.fresh {
        None
    } else {
        find_base(store, conversation, send.base.as_deref())?
    };
    let has_result = !send.fresh
        && (base.is_some() || conversation.is_some_and(|c| c.latest_result().is_some()));
    let limit = if has_result { 2 } else { 3 };
    if send.attach.len() > limit {
        return Err(too_many(has_result));
    }
    let given = match send.size {
        Some(s) => check_given(Some(s.width), Some(s.height))?,
        None => None,
    };
    build(prompt, given, base, &send.attach, conversation)
}

/// Same words and pictures as an earlier turn, new seed; the new turn replaces it.
pub fn retry_job(store: &Store, conversation: &Conversation, turn_id: &str) -> Result<Prepared> {
    let old = conversation
        .turns
        .iter()
        .find(|t| t.id == turn_id)
        .ok_or_else(|| bad("That message is not available to retry."))?;
    if old.kind == TurnKind::Upscale {
        return Err(bad(
            "An upscaled picture cannot be retried. Upscale the original again.",
        ));
    }
    let id = next_turn_id(conversation);
    let mut refs = Vec::new();
    let mut inputs = Vec::new();
    for input in &old.inputs {
        match input {
            Input::Turn { turn } => {
                let src = result_of(conversation, turn)?;
                let file = src.result.as_ref().map(|r| r.file.as_str()).unwrap_or("");
                let path = store.picture_path(&conversation.id, file)?;
                refs.push(read_reference(&path, old.size)?);
                inputs.push(input.clone());
            }
            Input::Attached { file, name } => {
                let path = store.picture_path(&conversation.id, file)?;
                let bytes = std::fs::read(&path)?;
                refs.push(read_reference_bytes(&bytes, name, old.size)?);
                // The copy made for the old turn is read again; the new turn gets its own copy.
                let ext = file.rsplit('.').next().unwrap_or("bin");
                let n = inputs
                    .iter()
                    .filter(|i| matches!(i, Input::Attached { .. }))
                    .count()
                    + 1;
                inputs.push(Input::Attached {
                    file: format!("attached/{id}-{n}.{ext}"),
                    name: name.clone(),
                });
            }
        }
    }
    let attachments = old
        .inputs
        .iter()
        .filter_map(|i| match i {
            Input::Attached { file, .. } => store.picture_path(&conversation.id, file).ok(),
            Input::Turn { .. } => None,
        })
        .collect::<Vec<_>>();
    let plan = Plan {
        kind: old.kind,
        size: old.size,
    };
    let seed = new_seed(&conversation.used_seeds());
    let words = Words {
        prompt: &old.prompt,
        memory: old.memory.clone(),
    };
    let mut prepared = finish(words, id, plan, refs, inputs, seed, &attachments);
    prepared.replaces = Some(old.id.clone());
    Ok(prepared)
}

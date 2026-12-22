//! One-off conversion of PyTorch pickle files (`.pt`, `.pth`) to `.safetensors`
//! (the design notes §3.3).
//!
//! Only candle's code-free pickle reader is used: it understands tensors and plain containers
//! and never runs Python code. The source file is only opened for reading, and the output goes
//! to `<models_dir>/converted/`, so the user's originals (hard links, Rule 11) stay untouched.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use candle_core::Tensor;
use candle_core::pickle::{Object, Stack, TensorInfo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AudioError, Result};
use crate::manifest::{FileKind, kind_of};

/// Folder under `models_dir` that receives the converted files.
pub use crate::model_files::{CONVERTED_DIR, converted_path};
/// Containers nested deeper than this are not searched.
const MAX_DEPTH: usize = 64;

/// The `.json` written beside every converted file.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ConvertMetadata {
    pub format_version: u32,
    pub source: String,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub created: String,
    pub tensors: Vec<TensorSummary>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TensorSummary {
    pub name: String,
    pub dtype: String,
    pub shape: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct ConvertReport {
    pub source: PathBuf,
    pub output: PathBuf,
    pub metadata: PathBuf,
    pub tensors: usize,
    /// True when an earlier conversion of the same file content was found and kept.
    pub already_done: bool,
}

/// Converts one pickle file. Running it again on an unchanged file does nothing.
pub fn convert_file(source: &Path, models_dir: &Path) -> Result<ConvertReport> {
    convert_file_as(source, converted_path(models_dir, source))
}

/// Converts one pickle file into exactly `output` (its `.json` goes beside it).
pub fn convert_file_as(source: &Path, output: PathBuf) -> Result<ConvertReport> {
    let fail = |reason: String| AudioError::Convert {
        path: source.to_path_buf(),
        reason,
    };
    if kind_of(source) != FileKind::Pickle {
        return Err(fail(
            "only .pt, .pth, .bin and .ckpt files are converted".into(),
        ));
    }
    let metadata_path = output.with_extension("json");
    let (source_sha256, source_bytes) = hash_file(source)?;

    if output.is_file()
        && let Some(old) = read_metadata(&metadata_path)
        && old.source_sha256 == source_sha256
    {
        return Ok(ConvertReport {
            source: source.to_path_buf(),
            output,
            metadata: metadata_path,
            tensors: old.tensors.len(),
            already_done: true,
        });
    }

    let tensors = read_pickle_tensors(source).map_err(fail)?;
    if tensors.is_empty() {
        return Err(fail("no tensors were found in the file".into()));
    }
    let summary = tensors
        .iter()
        .map(|(name, tensor)| TensorSummary {
            name: name.clone(),
            dtype: format!("{:?}", tensor.dtype()),
            shape: tensor.dims().to_vec(),
        })
        .collect::<Vec<_>>();
    let count = tensors.len();
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }

    // Temp names, then rename: a crash never leaves a half-written file that looks finished.
    let temp_tensors = output.with_extension("safetensors.tmp");
    candle_core::safetensors::save(
        &tensors.into_iter().collect::<HashMap<_, _>>(),
        &temp_tensors,
    )
    .map_err(|error| fail(format!("cannot write the converted file: {error}")))?;
    let metadata = ConvertMetadata {
        format_version: 1,
        source: source.to_string_lossy().into_owned(),
        source_sha256,
        source_bytes,
        created: now_rfc3339(),
        tensors: summary,
    };
    let temp_metadata = metadata_path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(&metadata)
        .map_err(|error| fail(format!("cannot write the metadata: {error}")))?;
    fs::write(&temp_metadata, json)?;
    fs::rename(&temp_tensors, &output)?;
    fs::rename(&temp_metadata, &metadata_path)?;
    Ok(ConvertReport {
        source: source.to_path_buf(),
        output,
        metadata: metadata_path,
        tensors: count,
        already_done: false,
    })
}

/// One file's result inside a folder run.
pub struct ConvertOutcome {
    pub source: PathBuf,
    pub result: Result<ConvertReport>,
}

/// Converts a file, or every pickle file under a folder (searched recursively, skipping the
/// `converted` folder itself). One bad file does not stop the others.
pub fn convert_path(source: &Path, models_dir: &Path) -> Result<Vec<ConvertOutcome>> {
    let files = if source.is_dir() {
        let mut found = Vec::new();
        collect_pickles(source, &models_dir.join(CONVERTED_DIR), &mut found)?;
        found.sort();
        found
    } else if source.is_file() {
        vec![source.to_path_buf()]
    } else {
        return Err(AudioError::Convert {
            path: source.to_path_buf(),
            reason: "no such file or folder".into(),
        });
    };
    Ok(files
        .into_iter()
        .map(|file| ConvertOutcome {
            result: convert_file(&file, models_dir),
            source: file,
        })
        .collect())
}

/// Converts every pickle file under `folder` into `converted` (`<converted>/<relative path>
/// .safetensors`), for a model that lives in somebody else's folder: nothing is written there.
pub fn convert_into(folder: &Path, converted: &Path) -> Result<Vec<ConvertOutcome>> {
    let mut files = Vec::new();
    collect_pickles(folder, converted, &mut files)?;
    files.sort();
    Ok(files
        .into_iter()
        .map(|file| {
            let output = file
                .strip_prefix(folder)
                .map(|relative| converted.join(relative).with_extension("safetensors"))
                .unwrap_or_default();
            ConvertOutcome {
                result: convert_file_as(&file, output),
                source: file,
            }
        })
        .collect())
}

fn collect_pickles(folder: &Path, skip: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            if path != skip {
                collect_pickles(&path, skip, found)?;
            }
        } else if kind_of(&path) == FileKind::Pickle {
            found.push(path);
        }
    }
    Ok(())
}

/// Reads every tensor of a pickle file, naming nested ones like `bert.module.bias`, list items
/// like `items[0].ref_code`, and a bare tensor `root`.
fn read_pickle_tensors(path: &Path) -> std::result::Result<Vec<(String, Tensor)>, String> {
    let file = File::open(path).map_err(|e| format!("cannot open the file: {e}"))?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|e| format!("not a PyTorch zip file: {e}"))?;
    let pickles: Vec<String> = archive
        .file_names()
        .filter_map(std::result::Result::ok)
        .filter(|name| name.ends_with("data.pkl"))
        .map(std::borrow::Cow::into_owned)
        .collect();
    let mut infos = Vec::new();
    for name in &pickles {
        let entry = archive.by_name(name).map_err(|e| format!("{name}: {e}"))?;
        let mut stack = Stack::empty();
        stack
            .read_loop(&mut BufReader::new(entry))
            .map_err(|e| format!("cannot read {name}: {e}"))?;
        let object = stack.finalize().map_err(|e| format!("{name}: {e}"))?;
        let dir = PathBuf::from(name.strip_suffix(".pkl").unwrap_or(name));
        collect(&object, &dir, "", 0, &mut infos);
    }
    let mut tensors = Vec::with_capacity(infos.len());
    for info in infos {
        let tensor = load_tensor(&mut archive, &info)?;
        tensors.push((info.name, tensor));
    }
    tensors.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(pair) = tensors.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!("the tensor name '{}' appears twice", pair[0].0));
    }
    Ok(tensors)
}

/// Finds tensor descriptions anywhere inside the pickled object.
fn collect(object: &Object, dir: &Path, prefix: &str, depth: usize, out: &mut Vec<TensorInfo>) {
    if depth > MAX_DEPTH {
        return;
    }
    let name = if prefix.is_empty() { "root" } else { prefix };
    if let Ok(Some(mut info)) = object
        .clone()
        .into_tensor_info(Object::Unicode(name.to_owned()), dir)
    {
        info.name = name.to_owned();
        out.push(info);
        return;
    }
    match object {
        Object::Dict(entries) => {
            for (key, value) in entries {
                let Object::Unicode(key) = key else { continue };
                let full = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                collect(value, dir, &full, depth + 1, out);
            }
        }
        Object::Tuple(values) | Object::List(values) => {
            for (index, value) in values.iter().enumerate() {
                collect(value, dir, &format!("{prefix}[{index}]"), depth + 1, out);
            }
        }
        Object::Build { callable, args } | Object::Reduce { callable, args } => {
            collect(callable, dir, prefix, depth + 1, out);
            collect(args, dir, prefix, depth + 1, out);
        }
        Object::PersistentLoad(inner) => collect(inner, dir, prefix, depth + 1, out),
        _ => {}
    }
}

/// Reads one tensor's values from the archive (the same layout rules as candle's own reader:
/// contiguous, or Fortran order, which is transposed back).
fn load_tensor<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    info: &TensorInfo,
) -> std::result::Result<Tensor, String> {
    let layout = &info.layout;
    let fortran = layout.is_fortran_contiguous();
    if !layout.is_contiguous() && !fortran {
        return Err(format!(
            "tensor '{}' is strided, which is not supported",
            info.name
        ));
    }
    let mut entry = archive
        .by_name(&info.path)
        .map_err(|e| format!("tensor '{}': {e}", info.name))?;
    let skip = layout.start_offset() as u64;
    // The shape comes from the file: check it against the stored bytes before allocating, so a
    // broken or hostile file gets an error instead of a huge allocation that ends the program.
    let needed = layout
        .dims()
        .iter()
        .try_fold(info.dtype.size_in_bytes(), |bytes, dim| {
            bytes.checked_mul(*dim)
        })
        .and_then(|bytes| u64::try_from(bytes).ok());
    let available = entry.size().saturating_sub(skip);
    let needed = match needed {
        Some(needed) if needed <= available => needed,
        _ => {
            return Err(format!(
                "tensor '{}' is shorter than its shape says ({available} bytes stored)",
                info.name
            ));
        }
    };
    if skip > 0 {
        std::io::copy(&mut (&mut entry).take(skip), &mut std::io::sink())
            .map_err(|e| format!("tensor '{}': {e}", info.name))?;
    }
    let needed = usize::try_from(needed).map_err(|e| format!("tensor '{}': {e}", info.name))?;
    let mut raw = vec![0u8; needed];
    entry
        .read_exact(&mut raw)
        .map_err(|e| format!("tensor '{}' is shorter than its shape says: {e}", info.name))?;
    let tensor = Tensor::from_raw_buffer(
        &raw,
        info.dtype,
        layout.shape().dims(),
        &candle_core::Device::Cpu,
    )
    .map_err(|e| format!("tensor '{}': {e}", info.name))?;
    let rank = layout.shape().rank();
    if rank > 1 && fortran {
        let reversed: Vec<usize> = layout.dims().iter().rev().copied().collect();
        let order: Vec<usize> = (0..rank).rev().collect();
        return tensor
            .reshape(reversed)
            .and_then(|t| t.permute(order))
            .and_then(|t| t.contiguous())
            .map_err(|e| format!("tensor '{}': {e}", info.name));
    }
    Ok(tensor)
}

fn hash_file(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    Ok((hex::encode(hasher.finalize()), total))
}

fn read_metadata(path: &Path) -> Option<ConvertMetadata> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn now_rfc3339() -> String {
    use time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;

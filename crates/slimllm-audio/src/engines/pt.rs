//! Kokoro's engine library reads voice packs only as PyTorch `.pt` archives held in memory.
//! Run time never opens pickle files from disk (the design notes §3.3), so the pack is read
//! from its converted `.safetensors` file and wrapped here into the smallest archive that
//! library accepts: one bare float tensor. Nothing is written to disk and nothing is executed;
//! the library's own code-free pickle reader parses it again.

use std::io::{Cursor, Write};
use std::path::Path;

use candle_core::Device;
use zip::write::SimpleFileOptions;

use crate::error::{AudioError, Result};

/// Reads the first tensor of a converted voice pack as `(shape, f32 values)`.
pub fn read_pack(path: &Path) -> Result<(Vec<usize>, Vec<f32>)> {
    crate::manifest::ensure_loadable(path)?;
    let engine = |what: &str, error: &dyn std::fmt::Display| {
        AudioError::Engine(format!("voice pack '{}': {what}: {error}", path.display()))
    };
    let tensors = candle_core::safetensors::load(path, &Device::Cpu)
        .map_err(|error| engine("cannot read", &error))?;
    let mut names: Vec<_> = tensors.keys().cloned().collect();
    names.sort();
    let name = names
        .first()
        .ok_or_else(|| engine("empty file", &"no tensors"))?;
    let tensor = &tensors[name];
    let shape = tensor.dims().to_vec();
    let values = tensor
        .to_dtype(candle_core::DType::F32)
        .and_then(|t| t.flatten_all())
        .and_then(|t| t.to_vec1::<f32>())
        .map_err(|error| engine("cannot convert", &error))?;
    Ok((shape, values))
}

/// Builds the in-memory `.pt` archive for one float32 tensor.
pub fn tensor_archive(shape: &[usize], values: &[f32]) -> Result<Vec<u8>> {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut put = |name: &str, data: &[u8]| -> std::io::Result<()> {
        zip.start_file(name, options)
            .map_err(std::io::Error::other)?;
        zip.write_all(data)
    };
    put("archive/data.pkl", &pickle(shape, values.len()))?;
    put("archive/data/0", &bytes)?;
    put("archive/version", b"3\n")?;
    let cursor = zip.finish().map_err(std::io::Error::other)?;
    Ok(cursor.into_inner())
}

/// Reads a converted voice pack and returns its `.pt` archive.
pub fn pack_to_pt(path: &Path) -> Result<Vec<u8>> {
    let (shape, values) = read_pack(path)?;
    tensor_archive(&shape, &values)
}

/// Pickle protocol 2 for `torch._utils._rebuild_tensor_v2(storage, 0, shape, stride, False,
/// OrderedDict())`, with `storage` a persistent id `("storage", FloatStorage, "0", "cpu", n)`.
fn pickle(shape: &[usize], elements: usize) -> Vec<u8> {
    let mut out = vec![0x80, 2];
    out.extend(b"ctorch._utils\n_rebuild_tensor_v2\n(");
    out.push(b'(');
    unicode(&mut out, "storage");
    out.extend(b"ctorch\nFloatStorage\n");
    unicode(&mut out, "0");
    unicode(&mut out, "cpu");
    int(&mut out, elements);
    out.extend(b"tQ");
    int(&mut out, 0);
    int_tuple(&mut out, shape);
    let mut stride = vec![1usize; shape.len()];
    for axis in (0..shape.len().saturating_sub(1)).rev() {
        stride[axis] = stride[axis + 1] * shape[axis + 1];
    }
    int_tuple(&mut out, &stride);
    out.push(0x89);
    out.extend(b"ccollections\nOrderedDict\n)RtR.");
    out
}

fn unicode(out: &mut Vec<u8>, text: &str) {
    out.push(b'X');
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
}

fn int(out: &mut Vec<u8>, value: usize) {
    out.push(b'J');
    out.extend((value as i32).to_le_bytes());
}

fn int_tuple(out: &mut Vec<u8>, values: &[usize]) {
    out.push(b'(');
    for value in values {
        int(out, *value);
    }
    out.push(b't');
}

#[cfg(test)]
#[path = "pt_tests.rs"]
mod tests;

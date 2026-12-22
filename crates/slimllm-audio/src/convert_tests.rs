use std::io::Write as _;

use candle_core::Device;
use sha2::{Digest, Sha256};

use super::*;

/// A value to pickle the way PyTorch does (protocol 2, a zip with `data.pkl` and one raw
/// storage file per tensor). Written by hand so the tests need no Python and no real model.
enum V {
    F32(Vec<usize>, Vec<f32>),
    I64(Vec<usize>, Vec<i64>),
    Dict(Vec<(&'static str, V)>),
    List(Vec<V>),
}

fn text(out: &mut Vec<u8>, value: &str) {
    out.push(b'X');
    out.extend((value.len() as u32).to_le_bytes());
    out.extend(value.as_bytes());
}

fn global(out: &mut Vec<u8>, module: &str, name: &str) {
    out.push(b'c');
    out.extend(format!("{module}\n{name}\n").bytes());
}

fn ints(out: &mut Vec<u8>, values: &[usize]) {
    if values.is_empty() {
        out.push(b')');
        return;
    }
    out.push(b'(');
    for value in values {
        out.push(b'J');
        out.extend((*value as i32).to_le_bytes());
    }
    out.push(b't');
}

fn tensor(
    out: &mut Vec<u8>,
    storages: &mut Vec<Vec<u8>>,
    class: &str,
    dims: &[usize],
    raw: Vec<u8>,
    elems: usize,
) {
    let key = storages.len().to_string();
    storages.push(raw);
    let mut stride = vec![1usize; dims.len()];
    for i in (0..dims.len().saturating_sub(1)).rev() {
        stride[i] = stride[i + 1] * dims[i + 1];
    }
    global(out, "torch._utils", "_rebuild_tensor_v2");
    out.push(b'(');
    out.push(b'(');
    text(out, "storage");
    global(out, "torch", class);
    text(out, &key);
    text(out, "cpu");
    out.push(b'J');
    out.extend((elems as i32).to_le_bytes());
    out.push(b't');
    out.push(b'Q'); // persistent id
    out.extend([b'K', 0]); // storage offset 0
    ints(out, dims);
    ints(out, &stride);
    out.push(0x89); // requires_grad = False
    out.push(b')'); // backward hooks
    out.push(b't');
    out.push(b'R');
}

fn emit(out: &mut Vec<u8>, storages: &mut Vec<Vec<u8>>, value: &V) {
    match value {
        V::F32(dims, data) => {
            let raw = data.iter().flat_map(|x| x.to_le_bytes()).collect();
            tensor(out, storages, "FloatStorage", dims, raw, data.len());
        }
        V::I64(dims, data) => {
            let raw = data.iter().flat_map(|x| x.to_le_bytes()).collect();
            tensor(out, storages, "LongStorage", dims, raw, data.len());
        }
        V::Dict(entries) => {
            out.push(b'}');
            out.push(b'(');
            for (key, value) in entries {
                text(out, key);
                emit(out, storages, value);
            }
            out.push(b'u');
        }
        V::List(items) => {
            out.push(b']');
            out.push(b'(');
            for item in items {
                emit(out, storages, item);
            }
            out.push(b'e');
        }
    }
}

fn write_pt(path: &Path, value: &V) {
    let mut pickle = vec![0x80, 2];
    let mut storages = Vec::new();
    emit(&mut pickle, &mut storages, value);
    pickle.push(b'.');
    let file = File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("arch/data.pkl", options).unwrap();
    zip.write_all(&pickle).unwrap();
    for (index, raw) in storages.iter().enumerate() {
        zip.start_file(format!("arch/data/{index}"), options)
            .unwrap();
        zip.write_all(raw).unwrap();
    }
    zip.finish().unwrap();
}

fn load(path: &Path) -> HashMap<String, Tensor> {
    candle_core::safetensors::load(path, &Device::Cpu).unwrap()
}

fn sha(path: &Path) -> String {
    hex::encode(Sha256::digest(fs::read(path).unwrap()))
}

fn flat_pickle() -> V {
    V::Dict(vec![
        (
            "weight",
            V::F32(vec![2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
        ),
        ("bias", V::F32(vec![3], vec![0.5, -0.5, 0.25])),
    ])
}

#[test]
fn a_flat_pickle_converts_with_its_values() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("m/voice.pt");
    fs::create_dir(source.parent().unwrap()).unwrap();
    write_pt(&source, &flat_pickle());
    let before = (fs::read(&source).unwrap(), sha(&source));

    let report = convert_file(&source, dir.path()).unwrap();

    assert_eq!(
        report.output,
        dir.path().join("converted/m/voice.safetensors")
    );
    assert_eq!(report.metadata, dir.path().join("converted/m/voice.json"));
    assert_eq!(report.tensors, 2);
    assert!(!report.already_done);
    let tensors = load(&report.output);
    assert_eq!(tensors["weight"].dims(), [2, 3]);
    assert_eq!(
        tensors["weight"]
            .flatten_all()
            .unwrap()
            .to_vec1::<f32>()
            .unwrap(),
        [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
    );
    assert_eq!(tensors["bias"].to_vec1::<f32>().unwrap(), [0.5, -0.5, 0.25]);
    // The source is exactly as it was.
    assert_eq!(fs::read(&source).unwrap(), before.0);
    assert_eq!(sha(&source), before.1);
}

#[test]
fn the_metadata_json_records_source_hash_and_tensors() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("voice.pt");
    write_pt(&source, &flat_pickle());

    let report = convert_file(&source, dir.path()).unwrap();

    let meta: ConvertMetadata =
        serde_json::from_slice(&fs::read(&report.metadata).unwrap()).unwrap();
    assert_eq!(meta.format_version, 1);
    assert_eq!(meta.source_sha256, sha(&source));
    assert_eq!(meta.source_bytes, fs::metadata(&source).unwrap().len());
    assert_eq!(meta.source, source.to_string_lossy());
    assert!(meta.created.contains('T'), "{}", meta.created);
    let names: Vec<_> = meta.tensors.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["bias", "weight"]);
    assert_eq!(meta.tensors[1].dtype, "F32");
    assert_eq!(meta.tensors[1].shape, [2, 3]);
}

#[test]
fn nested_dicts_lists_and_bare_tensors_get_readable_names() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("kokoro.pth");
    write_pt(
        &nested,
        &V::Dict(vec![
            (
                "bert",
                V::Dict(vec![("module.bias", V::F32(vec![2], vec![1.0, 2.0]))]),
            ),
            (
                "decoder",
                V::Dict(vec![("module.w", V::F32(vec![1, 1, 1], vec![9.0]))]),
            ),
        ]),
    );
    let prompt = dir.path().join("prompt.pt");
    write_pt(
        &prompt,
        &V::Dict(vec![(
            "items",
            V::List(vec![V::Dict(vec![
                ("ref_code", V::I64(vec![2, 2], vec![1, 2, 3, 4])),
                ("ref_spk_embedding", V::F32(vec![2], vec![0.5, 0.25])),
            ])]),
        )]),
    );
    let bare = dir.path().join("af_heart.pt");
    write_pt(&bare, &V::F32(vec![2, 1, 2], vec![1.0, 2.0, 3.0, 4.0]));

    let nested = load(&convert_file(&nested, dir.path()).unwrap().output);
    assert_eq!(
        nested["bert.module.bias"].to_vec1::<f32>().unwrap(),
        [1.0, 2.0]
    );
    assert!(nested.contains_key("decoder.module.w"));

    let prompt = load(&convert_file(&prompt, dir.path()).unwrap().output);
    let code = &prompt["items[0].ref_code"];
    assert_eq!(code.dtype(), candle_core::DType::I64);
    assert_eq!(
        code.flatten_all().unwrap().to_vec1::<i64>().unwrap(),
        [1, 2, 3, 4]
    );
    assert!(prompt.contains_key("items[0].ref_spk_embedding"));

    let bare = load(&convert_file(&bare, dir.path()).unwrap().output);
    assert_eq!(bare["root"].dims(), [2, 1, 2]);
}

#[test]
fn running_again_keeps_the_result_and_a_changed_file_converts_again() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("voice.pt");
    write_pt(&source, &flat_pickle());
    let first = convert_file(&source, dir.path()).unwrap();
    let again = convert_file(&source, dir.path()).unwrap();
    assert!(again.already_done);
    assert_eq!(again.tensors, 2);

    write_pt(
        &source,
        &V::Dict(vec![("only", V::F32(vec![1], vec![7.0]))]),
    );
    let changed = convert_file(&source, dir.path()).unwrap();
    assert!(!changed.already_done);
    assert_eq!(changed.output, first.output);
    assert_eq!(load(&changed.output).len(), 1);
}

#[test]
fn files_under_the_models_folder_keep_their_place_and_others_use_their_folder() {
    let models = Path::new("M");
    assert_eq!(
        converted_path(models, &models.join("Kokoro/voices/af_heart.pt")),
        models.join("converted/Kokoro/voices/af_heart.safetensors")
    );
    assert_eq!(
        converted_path(models, Path::new("Other/prompts/a.pt")),
        models.join("converted/prompts/a.safetensors")
    );
}

#[test]
fn bad_input_is_refused_and_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let notzip = dir.path().join("broken.pt");
    fs::write(&notzip, b"not a zip file").unwrap();
    let safe = dir.path().join("done.safetensors");
    fs::write(&safe, b"x").unwrap();
    let empty = dir.path().join("empty.pt");
    write_pt(&empty, &V::Dict(vec![]));

    for source in [&notzip, &safe, &empty, &dir.path().join("missing.pt")] {
        let error = convert_file(source, dir.path()).unwrap_err();
        assert!(
            matches!(error, AudioError::Convert { .. } | AudioError::Io(_)),
            "{error}"
        );
    }
    assert!(
        !dir.path().join("converted").exists(),
        "no half-made output"
    );
    assert_eq!(fs::read(&notzip).unwrap(), b"not a zip file");
}

#[test]
fn a_shape_larger_than_the_stored_data_is_refused_without_allocating_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("huge.pt");
    // Claims 2e9 x 2e9 floats (16 EB) but stores two.
    write_pt(
        &source,
        &V::Dict(vec![(
            "w",
            V::F32(vec![2_000_000_000, 2_000_000_000], vec![1.0, 2.0]),
        )]),
    );

    let error = convert_file(&source, dir.path()).unwrap_err().to_string();

    assert!(error.contains("shorter than its shape says"), "{error}");
    assert!(!dir.path().join("converted").exists());
}

#[test]
fn a_folder_converts_every_pickle_and_one_bad_file_does_not_stop_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let prompts = dir.path().join("prompts");
    fs::create_dir_all(prompts.join("sub")).unwrap();
    write_pt(&prompts.join("a.pt"), &flat_pickle());
    write_pt(&prompts.join("sub/b.pt"), &flat_pickle());
    fs::write(prompts.join("bad.pt"), b"junk").unwrap();
    fs::write(prompts.join("notes.txt"), b"ignored").unwrap();

    let outcomes = convert_path(&prompts, dir.path()).unwrap();

    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes.iter().filter(|o| o.result.is_ok()).count(), 2);
    assert!(dir.path().join("converted/prompts/a.safetensors").is_file());
    assert!(
        dir.path()
            .join("converted/prompts/sub/b.safetensors")
            .is_file()
    );
    // A second run over the same folder must not pick up its own output.
    let again = convert_path(dir.path(), dir.path()).unwrap();
    assert!(
        again
            .iter()
            .all(|o| !o.source.starts_with(dir.path().join("converted")))
    );
    assert!(convert_path(&dir.path().join("nope"), dir.path()).is_err());
}

/// Real files: `SLIMLLM_AUDIO_MODELS=C:\Models\Audio cargo nextest run --run-ignored only -p
/// slimllm-audio`. Output goes to a temp folder; the models folder is only read.
#[test]
#[ignore = "needs the real model files"]
fn real_kokoro_files_and_the_33_voice_prompts_convert() {
    let models =
        PathBuf::from(std::env::var_os("SLIMLLM_AUDIO_MODELS").expect("SLIMLLM_AUDIO_MODELS"));
    let out = tempfile::tempdir().unwrap();

    let weights = convert_file(&models.join("Kokoro-82M/kokoro-v1_0.pth"), out.path()).unwrap();
    assert_eq!(weights.tensors, 548);
    let voice = convert_file(&models.join("Kokoro-82M/voices/af_heart.pt"), out.path()).unwrap();
    assert_eq!(load(&voice.output)["root"].dims(), [510, 1, 256]);

    let outcomes = convert_path(&models.join("voices/qwen3-prompts"), out.path()).unwrap();
    assert_eq!(outcomes.len(), 33);
    for outcome in &outcomes {
        let report = outcome.result.as_ref().unwrap_or_else(|e| panic!("{e}"));
        let tensors = load(&report.output);
        assert!(
            tensors.keys().any(|name| name.ends_with("ref_code")),
            "{:?}",
            outcome.source
        );
        assert!(
            tensors
                .keys()
                .any(|name| name.ends_with("ref_spk_embedding"))
        );
    }
}

#[test]
fn a_found_folder_converts_into_the_data_folder_and_is_left_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let found = tmp.path().join("found");
    std::fs::create_dir_all(found.join("voices")).unwrap();
    write_pt(&found.join("model.pth"), &flat_pickle());
    write_pt(&found.join("voices").join("af.pt"), &flat_pickle());
    let before = (
        sha(&found.join("model.pth")),
        sha(&found.join("voices/af.pt")),
    );
    let converted = tmp.path().join("data/audio/converted/tiny");

    let outcomes = convert_into(&found, &converted).unwrap();

    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().all(|o| o.result.is_ok()));
    assert!(converted.join("model.safetensors").is_file());
    assert!(converted.join("voices/af.safetensors").is_file());
    let mut names: Vec<_> = std::fs::read_dir(&found)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["model.pth", "voices"]);
    assert_eq!(
        before,
        (
            sha(&found.join("model.pth")),
            sha(&found.join("voices/af.pt"))
        )
    );
}

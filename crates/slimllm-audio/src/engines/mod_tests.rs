use super::*;
use crate::manifest::Manifest;

const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn list() -> String {
    format!(
        r#"
format_version = 1

[[model]]
id = "tiny"
name = "Tiny"
engine = "kokoro"
dir = "Tiny"
default = true
status = "installed"
source = "test"
licence = "test"
files = [
  {{ path = "config.json", bytes = 2, sha256 = "{ZEROS}" }},
  {{ path = "weights.pth", bytes = 3, sha256 = "{ZEROS}", convert = true }},
]

[[model]]
id = "later"
name = "Later"
engine = "omnivoice"
dir = "Later"
status = "download"
source = "test"
licence = "test"
files_from = "huggingface"
"#
    )
}

fn setup(convert: bool, config_len: usize) -> (tempfile::TempDir, ModelSpec) {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("Tiny");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("config.json"), vec![b'x'; config_len]).unwrap();
    std::fs::write(model.join("weights.pth"), b"abc").unwrap();
    if convert {
        let copy = crate::convert::converted_path(dir.path(), &model.join("weights.pth"));
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(copy, b"st").unwrap();
    }
    let spec = Manifest::parse(&list()).unwrap().models[0].clone();
    (dir, spec)
}

#[test]
fn a_converted_model_is_ready() {
    let (dir, spec) = setup(true, 2);
    assert_eq!(RealFactory::problem(&spec, dir.path()), None);
}

#[test]
fn an_unconverted_model_says_how_to_convert_it() {
    let (dir, spec) = setup(false, 2);
    let problem = RealFactory::problem(&spec, dir.path()).unwrap();
    assert!(problem.contains("slimllm audio convert"), "{problem}");
}

#[test]
fn a_file_with_the_wrong_size_counts_as_missing() {
    let (dir, spec) = setup(true, 5);
    let problem = RealFactory::problem(&spec, dir.path()).unwrap();
    assert!(problem.contains("config.json"), "{problem}");
}

#[test]
fn engines_this_build_cannot_run_are_not_offered() {
    let manifest = Manifest::parse(&list()).unwrap();
    assert!(RealFactory::can_run(&manifest.models[0]));
    assert!(!RealFactory::can_run(&manifest.models[1]));
}

#[test]
fn the_built_in_list_has_engines_for_kokoro_qwen_and_vibevoice() {
    let manifest = Manifest::built_in().unwrap();
    let mut engines: Vec<_> = manifest
        .models
        .iter()
        .filter(|spec| RealFactory::can_run(spec))
        .map(|spec| spec.engine.as_str())
        .collect();
    engines.sort();
    engines.dedup();
    assert_eq!(
        engines,
        vec![
            "indextts2",
            "kokoro",
            "qwen3-tts",
            "qwen3-tts-clone",
            "vibevoice"
        ]
    );
}

#[test]
fn a_missing_models_folder_lists_nothing() {
    let factory = RealFactory::new("no-such-data-dir");
    let cfg = AudioConfig {
        models_dir: Some(PathBuf::from("no-such-models-dir")),
        ..AudioConfig::default()
    };
    assert!(factory.installed(&cfg).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a physical Metal device"]
fn gpu_selection_runs_a_metal_kernel() -> candle_core::Result<()> {
    let selection = to_selection(Device::Gpu);
    assert!(matches!(selection, DeviceSelection::Metal(0)));
    let device = selection.resolve()?;
    let squared = candle_core::Tensor::new(&[2.0_f32, 3.0], &device)?.sqr()?;
    assert_eq!(squared.to_vec1::<f32>()?, [4.0, 9.0]);
    Ok(())
}

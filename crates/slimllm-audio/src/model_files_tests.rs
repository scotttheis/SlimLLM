use slimllm_core::models::places::PlaceEntry;

use super::*;
use crate::manifest::Manifest;

const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn spec() -> ModelSpec {
    let list = format!(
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
"#
    );
    Manifest::parse(&list).unwrap().models[0].clone()
}

fn fill(dir: &Path, config_len: usize) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("config.json"), vec![b'x'; config_len]).unwrap();
    std::fs::write(dir.join("weights.pth"), b"abc").unwrap();
}

fn register(data: &Path, path: &Path) -> Places {
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "tiny".into(),
        kind: Kind::Audio,
        path: path.to_path_buf(),
        found_in: None,
    });
    places.save(data).unwrap();
    places
}

#[test]
fn a_registered_place_wins() {
    let tmp = tempfile::tempdir().unwrap();
    let (models, found, data) = (
        tmp.path().join("models"),
        tmp.path().join("found"),
        tmp.path().join("data"),
    );
    fill(&models.join("Tiny"), 2);
    fill(&found, 2);
    let places = register(&data, &found);
    assert_eq!(model_dir(&spec(), &models, &places), found);
    assert_eq!(
        model_dir(&spec(), &models, &Places::default()),
        models.join("Tiny")
    );
}

#[test]
fn an_incomplete_place_falls_back_to_the_models_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (models, found, data) = (
        tmp.path().join("models"),
        tmp.path().join("found"),
        tmp.path().join("data"),
    );
    fill(&found, 5); // wrong size
    let places = register(&data, &found);
    assert_eq!(model_dir(&spec(), &models, &places), models.join("Tiny"));
}

#[test]
fn a_found_model_is_ready_once_converted_into_the_data_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (models, found, data) = (
        tmp.path().join("models"),
        tmp.path().join("found"),
        tmp.path().join("data"),
    );
    fill(&found, 2);
    register(&data, &found);
    let problem = problem_at(&spec(), &models, &data).unwrap();
    assert!(problem.contains("not converted"), "{problem}");
    let copy = converted_file(&converted_dir(&data, "tiny", &found), "weights.pth");
    assert_eq!(copy, data.join("audio/converted/tiny/weights.safetensors"));
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::write(copy, b"st").unwrap();
    assert_eq!(problem_at(&spec(), &models, &data), None);
}

#[test]
fn an_unregistered_folder_keeps_the_converted_folder_beside_it() {
    let dir = Path::new("models").join("Tiny");
    assert_eq!(
        converted_dir(Path::new("no-such-data"), "tiny", &dir),
        Path::new("models").join("converted").join("Tiny")
    );
}

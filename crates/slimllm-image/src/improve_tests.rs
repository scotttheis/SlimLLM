use super::*;

/// The built-in catalogs with 4-byte parts: the real sizes would fill the disk.
fn small() -> (Catalog, ImproveCatalog) {
    let (mut base, mut improve) = (
        Catalog::qwen_image().unwrap(),
        ImproveCatalog::built_in().unwrap(),
    );
    for part in base.parts.iter_mut().chain(&mut improve.parts) {
        part.bytes = 4;
    }
    (base, improve)
}

fn make(dir: &Path, part: &Part, len: u64) {
    let file = dir.join(&part.path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::File::create(file).unwrap().set_len(len).unwrap();
}

fn install_base(root: &Path) {
    let (base, _) = small();
    for part in &base.parts {
        make(&root.join(&base.id), part, part.bytes);
    }
}

fn install_improve(root: &Path, short_by: u64) -> PathBuf {
    let (_, improve) = small();
    let part = &improve.parts[0];
    let dir = root.join(&improve.id);
    make(&dir, part, part.bytes - short_by);
    dir.join(&part.path)
}

fn locate(images_dir: &Path, default_dir: &Path) -> Result<ImageBundle> {
    let (base, improve) = small();
    improve.locate_in(&base, &Places::default(), images_dir, default_dir)
}

#[test]
fn the_built_in_catalog_matches_the_measured_file() {
    let catalog = ImproveCatalog::built_in().unwrap();
    assert_eq!(catalog.id, "qwen-image-2.1-omni-improve");
    assert_eq!(catalog.generation.steps, 35);
    assert_eq!(catalog.generation.negative_prompt, " ");
    let measured: toml::Value =
        toml::from_str(include_str!("../../../docs/build/improve_files.toml")).unwrap();
    let part = measured["part"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["role"].as_str() == Some("transformer-bf16"))
        .unwrap();
    assert_eq!(
        part["bytes"].as_integer(),
        Some(catalog.parts[0].bytes as i64)
    );
    assert_eq!(
        part["sha256"].as_str(),
        Some(catalog.parts[0].sha256.as_str())
    );
    assert_eq!(part["url"].as_str(), Some(catalog.parts[0].url.as_str()));
}

#[test]
fn bad_catalogs_are_refused() {
    let two_parts = format!(
        "{BUILT_IN}\n[[part]]{}",
        BUILT_IN.split("[[part]]").nth(1).unwrap()
    );
    let wrong_base = BUILT_IN.replace("q4km-turbo8", "other");
    let with_lora = BUILT_IN.replace("lora_file = \"\"", "lora_file = \"x.safetensors\"");
    let outside = BUILT_IN.replace("path = \"qwen", "path = \"../qwen");
    for text in [two_parts, wrong_base, with_lora, outside] {
        assert_ne!(text, BUILT_IN);
        assert!(ImproveCatalog::parse(&text).is_err(), "{text}");
    }
}

#[test]
fn the_file_next_to_the_picture_model_is_found() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("models");
    install_base(&root);
    let file = install_improve(&root, 0);
    let found = locate(&tmp.path().join("empty"), &root).unwrap();
    assert_eq!(found.id, "qwen-image-2.1-omni-improve");
    assert_eq!(found.diffusion_model, file);
    assert_eq!(found.dir, root.join(Catalog::qwen_image().unwrap().id));
}

#[test]
fn the_file_in_another_images_folder_is_found() {
    let tmp = tempfile::tempdir().unwrap();
    let models = tmp.path().join("models");
    let custom = tmp.path().join("custom");
    install_base(&models);
    let file = install_improve(&custom, 0);
    let found = locate(&custom, &models).unwrap();
    assert_eq!(found.diffusion_model, file);
}

#[test]
fn a_short_file_or_a_missing_picture_model_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("models");
    install_improve(&root, 0);
    assert!(matches!(locate(&root, &root), Err(ImageError::NeedsModel)));
    assert!(matches!(
        locate_improve(&root, &root, tmp.path()),
        Err(ImageError::NeedsModel)
    ));
    install_base(&root);
    install_improve(&root, 1);
    assert!(matches!(
        locate(&root, &root),
        Err(ImageError::NeedsImproveModel)
    ));
}

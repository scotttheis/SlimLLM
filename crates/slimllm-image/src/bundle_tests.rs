use super::*;

fn make(dir: &Path, catalog: &Catalog, full: bool) {
    let root = dir.join(&catalog.id);
    for p in &catalog.parts {
        let f = root.join(&p.path);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        let file = std::fs::File::create(f).unwrap();
        file.set_len(if full { p.bytes } else { 3 }).unwrap();
    }
}

#[test]
fn bundle_catalog_parses() {
    let c = Catalog::qwen_image().unwrap();
    assert_eq!(c.generation.steps, 8);
    assert_eq!(c.generation.custom_sigmas.len(), 9);
    assert_eq!(c.parts.len(), 23);
}

#[test]
fn bundle_total_matches_total_gb() {
    let c = Catalog::built_in().unwrap();
    let sum: u64 = c.parts.iter().map(|p| p.bytes).sum();
    let gb = sum as f64 / 1e9;
    assert!(
        (gb - c.total_gb).abs() / c.total_gb < 0.01,
        "{gb} vs {}",
        c.total_gb
    );
}

#[test]
fn bundle_unknown_role_is_an_error() {
    let text = QWEN_IMAGE.replacen("role = \"vae\"", "role = \"mystery\"", 1);
    assert!(Catalog::parse(&text).is_err());
}

#[test]
fn bundle_bad_toml_and_unsafe_path_are_errors() {
    assert!(Catalog::parse("nonsense = [").is_err());
    let text = QWEN_IMAGE.replacen("path = \"vae/config.json\"", "path = \"../x\"", 1);
    assert!(Catalog::parse(&text).is_err());
}

#[test]
fn bundle_missing_folder_needs_model() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(matches!(
        find_bundle(tmp.path()),
        Err(ImageError::NeedsModel)
    ));
}

#[test]
fn bundle_short_files_need_model() {
    let tmp = tempfile::tempdir().unwrap();
    make(tmp.path(), &Catalog::built_in().unwrap(), false);
    assert!(matches!(
        find_bundle(tmp.path()),
        Err(ImageError::NeedsModel)
    ));
}

#[test]
fn bundle_one_missing_part_needs_model() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Catalog::built_in().unwrap();
    make(tmp.path(), &c, true);
    std::fs::remove_file(tmp.path().join(&c.id).join(&c.first("vae").unwrap().path)).unwrap();
    assert!(matches!(
        find_bundle(tmp.path()),
        Err(ImageError::NeedsModel)
    ));
}

#[test]
fn bundle_full_sizes_resolve_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Catalog::qwen_image().unwrap();
    make(tmp.path(), &c, true);
    let b = find_in(&c, tmp.path()).unwrap();
    let dir = tmp.path().join(&c.id);
    assert_eq!(b.dir, dir);
    assert_eq!(
        b.diffusion_model,
        dir.join("qwen-image-2.1-step90000-Q4_K_M.gguf")
    );
    assert_eq!(b.vae, dir.join("vae/diffusion_pytorch_model.safetensors"));
    assert_eq!(b.llm, dir.join("text_encoder"));
    assert_eq!(b.llm_vision, None);
    assert_eq!(b.lora_dir, dir);
    assert_eq!(b.lora_file, "chatrlabs-omni-turbo-8step-fp32.safetensors");
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn klein_resolves_its_quantized_encoder_and_built_in_schedule() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = Catalog::built_in().unwrap();
    make(tmp.path(), &catalog, true);
    let bundle = find_bundle(tmp.path()).unwrap();
    assert_eq!(bundle.llm, bundle.dir.join("Qwen3-4B-Q4_K_M.gguf"));
    assert_eq!(catalog.generation.steps, 4);
    assert!(catalog.generation.custom_sigmas.is_empty());
    assert!(bundle.lora_file.is_empty());
}

#[test]
#[ignore = "needs the real model folder on E:"]
fn bundle_real_folder() {
    find_bundle(Path::new(r"C:\Models\Image")).unwrap();
}

fn place(data: &Path, catalog: &Catalog, dir: &Path) {
    use slimllm_core::models::places::PlaceEntry;
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: catalog.id.clone(),
        kind: Kind::Image,
        path: dir.join(&catalog.id),
        found_in: Some("other app".into()),
    });
    places.save(data).unwrap();
}

#[test]
fn locate_finds_the_custom_folder_and_the_default_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Catalog::built_in().unwrap();
    let (custom, default, data) = (
        tmp.path().join("custom"),
        tmp.path().join("default"),
        tmp.path().join("data"),
    );
    assert!(matches!(
        locate_bundle(&custom, &default, &data),
        Err(ImageError::NeedsModel)
    ));
    make(&default, &c, true);
    assert_eq!(
        locate_bundle(&custom, &default, &data).unwrap().dir,
        default.join(&c.id)
    );
    make(&custom, &c, true);
    assert_eq!(
        locate_bundle(&custom, &default, &data).unwrap().dir,
        custom.join(&c.id)
    );
}

#[test]
fn locate_prefers_a_registered_place() {
    let tmp = tempfile::tempdir().unwrap();
    let c = Catalog::built_in().unwrap();
    let (other, default, data) = (
        tmp.path().join("other"),
        tmp.path().join("default"),
        tmp.path().join("data"),
    );
    make(&other, &c, true);
    make(&default, &c, true);
    place(&data, &c, &other);
    assert_eq!(
        locate_bundle(&default, &default, &data).unwrap().dir,
        other.join(&c.id)
    );
}

use std::fs;

use slimllm_core::paths::AppPaths;

use super::*;
use crate::worker_types::real_bundle_finder;

#[test]
fn the_model_finder_uses_only_the_selected_folder_and_its_settings() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("My Flux");
    let paths = AppPaths::from_roots(temp.path().join("config"), temp.path().join("data"), None);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(MANIFEST), "name = 'My model'\ndiffusion_model = 'diffusion.gguf'\ntext_encoder = 'encoder.gguf'\nvae = 'vae.safetensors'\nsteps = 7\ncfg = 1.5\n").unwrap();
    for file in ["diffusion.gguf", "encoder.gguf", "vae.safetensors"] {
        fs::write(dir.join(file), b"model fixture").unwrap();
    }
    let model = add(paths.data_dir(), &dir).unwrap();
    let same = add(paths.data_dir(), &dir).unwrap();
    assert_eq!(same.id, model.id);
    assert_eq!(list(paths.data_dir()).len(), 1);
    let find = real_bundle_finder(&paths, &temp.path().join("built-in"));
    assert!(matches!(find(), Err(ImageError::NeedsModel)));
    select(paths.data_dir(), &model.id).unwrap();
    let bundle = find().unwrap();
    assert_eq!(bundle.id, model.id);
    assert_eq!(bundle.llm, dir.canonicalize().unwrap().join("encoder.gguf"));
    assert_eq!(bundle.generation.steps, 7);
    fs::rename(dir.join("encoder.gguf"), dir.join("moved.gguf")).unwrap();
    assert!(find().is_err());
    assert!(!list(paths.data_dir())[0].ready());
}

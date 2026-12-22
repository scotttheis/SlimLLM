use super::*;

fn bundle_dir(models: &Path, catalog: &Catalog) -> std::path::PathBuf {
    models.join(&catalog.id)
}

fn make(dir: &Path, part: &crate::bundle::Part, len: u64) {
    let file = dir.join(&part.path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::File::create(file).unwrap().set_len(len).unwrap();
}

#[test]
fn a_missing_bundle_is_a_download_of_the_total() {
    let tmp = tempfile::tempdir().unwrap();
    let rows = hub_entries(tmp.path(), tmp.path(), &Places::default());
    assert_eq!(rows.len(), 8);
    let row = &rows[1];
    assert_eq!(row.kind, Kind::Image);
    assert_eq!(row.min_vram_mib, Some(3072));
    assert!(row.place.is_none());
    assert_eq!(
        row.availability,
        Availability::Download {
            bytes_left: row.bytes_total()
        }
    );
    assert!(row.files[0].path.starts_with(&format!("{}/", row.id)));
}

#[test]
fn a_complete_bundle_is_ready_with_its_place() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = Catalog::qwen_image().unwrap();
    let dir = bundle_dir(tmp.path(), &catalog);
    for part in &catalog.parts {
        make(&dir, part, part.bytes);
    }
    let rows = hub_entries(tmp.path(), tmp.path(), &Places::default());
    let row = rows.iter().find(|row| row.id == catalog.id).unwrap();
    assert_eq!(row.availability, Availability::Ready);
    assert_eq!(row.place.as_ref().unwrap().path, dir);
}

#[test]
fn a_partial_bundle_is_a_download_of_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = Catalog::qwen_image().unwrap();
    let dir = bundle_dir(tmp.path(), &catalog);
    for part in catalog.parts.iter().skip(1) {
        make(&dir, part, part.bytes);
    }
    let rows = hub_entries(tmp.path(), tmp.path(), &Places::default());
    let row = rows.iter().find(|row| row.id == catalog.id).unwrap();
    assert_eq!(
        row.availability,
        Availability::Download {
            bytes_left: catalog.parts[0].bytes
        }
    );
}

#[test]
fn a_bundle_in_the_custom_images_folder_is_ready() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = Catalog::qwen_image().unwrap();
    let custom = tmp.path().join("custom");
    for part in &catalog.parts {
        make(&custom.join(&catalog.id), part, part.bytes);
    }
    let rows = hub_entries(&tmp.path().join("models"), &custom, &Places::default());
    let row = rows.iter().find(|row| row.id == catalog.id).unwrap();
    assert_eq!(row.availability, Availability::Ready);
    assert_eq!(row.place.as_ref().unwrap().path, custom.join(&catalog.id));
}

#[test]
fn a_bundle_in_the_download_folder_is_ready_when_the_custom_folder_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = Catalog::qwen_image().unwrap();
    let models = tmp.path().join("models");
    let dir = models.join("Image").join(&catalog.id);
    for part in &catalog.parts {
        make(&dir, part, part.bytes);
    }
    let rows = hub_entries(&models, &tmp.path().join("custom"), &Places::default());
    let row = rows.iter().find(|row| row.id == catalog.id).unwrap();
    assert_eq!(row.availability, Availability::Ready);
    assert_eq!(row.place.as_ref().unwrap().path, dir);
}

#[test]
fn the_improve_model_is_a_second_entry_ready_once_its_file_is_there() {
    let tmp = tempfile::tempdir().unwrap();
    let rows = hub_entries(tmp.path(), tmp.path(), &Places::default());
    assert_eq!(rows.len(), 8);
    let row = rows.last().unwrap();
    assert_eq!(row.id, "qwen-image-2.1-omni-improve");
    assert_eq!(row.kind, Kind::Image);
    assert_eq!(row.min_vram_mib, Some(23552));
    assert_eq!(
        row.availability,
        Availability::Download {
            bytes_left: 14_230_297_376
        }
    );
    assert!(
        row.files[0]
            .path
            .starts_with("qwen-image-2.1-omni-improve/")
    );

    // Small stand-ins: the real sizes would fill the disk.
    let (mut base, mut improve) = (
        Catalog::qwen_image().unwrap(),
        ImproveCatalog::built_in().unwrap(),
    );
    for part in base.parts.iter_mut().chain(&mut improve.parts) {
        part.bytes = 4;
    }
    let dir = bundle_dir(tmp.path(), &base);
    for part in &base.parts {
        make(&dir, part, part.bytes);
    }
    let folder = tmp.path().join(&improve.id);
    make(&folder, &improve.parts[0], 4);
    let row = improve_entry(&base, &improve, tmp.path(), tmp.path(), &Places::default()).unwrap();
    assert_eq!(row.availability, Availability::Ready);
    assert_eq!(row.place.unwrap().path, folder);
}

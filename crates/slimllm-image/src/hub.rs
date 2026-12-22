//! The Image bundles as entries of the combined model list (the hub in `slimllm-mcp`).

use std::path::Path;

use slimllm_core::models::places::Places;
use slimllm_core::models::{Availability, Entry, FileSpec, Kind, Place};

use crate::bundle::{Catalog, Part, find_in, registered_place};
use crate::improve::{IMPROVE_MIN_TOTAL_MIB, ImproveCatalog};

/// Legacy folder under the Chat models directory.
const LEGACY_IMAGE_DIR: &str = "Image";

/// Least GPU memory the bundle runs in (with offloading), in MiB.
const MIN_VRAM_MIB: u64 = 3072;

/// The built-in picture model, then the Improve model. Downloads go to `<images_dir>/<id>`;
/// `<models_dir>/Image/<id>` remains a discovery fallback for older installs.
#[must_use]
pub fn hub_entries(models_dir: &Path, images_dir: &Path, places: &Places) -> Vec<Entry> {
    let improve = Catalog::qwen_image()
        .and_then(|base| Ok((base, ImproveCatalog::built_in()?)))
        .ok()
        .and_then(|(base, improve)| improve_entry(&base, &improve, models_dir, images_dir, places));
    Catalog::shipped()
        .into_iter()
        .flatten()
        .map(|catalog| picture_entry(&catalog, models_dir, images_dir, places))
        .chain([improve])
        .flatten()
        .collect()
}

fn files(id: &str, parts: &[Part]) -> Vec<FileSpec> {
    parts
        .iter()
        .map(|p| FileSpec {
            path: format!("{id}/{}", p.path),
            bytes: p.bytes,
            sha256: p.sha256.clone(),
            url: p.url.clone(),
        })
        .collect()
}

fn picture_entry(
    catalog: &Catalog,
    models_dir: &Path,
    images_dir: &Path,
    places: &Places,
) -> Option<Entry> {
    let page = catalog
        .parts
        .iter()
        .find(|p| p.role == "transformer")
        .map(|p| format!("https://huggingface.co/{}", p.repo));
    let licence = catalog.parts.first().map(|p| p.licence.clone());
    let mut entry = Entry {
        id: catalog.id.clone(),
        kind: Kind::Image,
        name: catalog.name.clone(),
        about: format!(
            "Makes pictures from a description, on this PC. About {:.0} GB to download.",
            catalog.total_gb
        ),
        files: files(&catalog.id, &catalog.parts),
        licence: licence.unwrap_or_default(),
        gated: false,
        min_vram_mib: Some(MIN_VRAM_MIB),
        suggested: false,
        place: None,
        engine_id: None,
        page,
        local_bytes: None,
        availability: Availability::Ready,
    };
    let normal = models_dir.join(LEGACY_IMAGE_DIR);
    if let Some(place) = registered_place(catalog, places) {
        entry.place = Some(Place {
            path: place.path.clone(),
            found_in: place.found_in.clone(),
        });
    } else if let Ok(bundle) = find_in(catalog, images_dir).or_else(|_| find_in(catalog, &normal)) {
        entry.place = Some(Place {
            path: bundle.dir,
            found_in: None,
        });
    } else {
        entry.availability = Availability::Download {
            bytes_left: entry.bytes_left(images_dir),
        };
    }
    Some(entry)
}

fn improve_entry(
    base: &Catalog,
    catalog: &ImproveCatalog,
    models_dir: &Path,
    images_dir: &Path,
    places: &Places,
) -> Option<Entry> {
    let part = catalog.parts.first()?;
    let mut entry = Entry {
        id: catalog.id.clone(),
        kind: Kind::Image,
        name: catalog.name.clone(),
        about: format!(
            "Lets Improve rework a picture at higher quality, on 24 GB graphics cards. About {:.0} GB to download.",
            catalog.total_gb
        ),
        files: files(&catalog.id, &catalog.parts),
        licence: part.licence.clone(),
        gated: false,
        min_vram_mib: Some(u64::from(IMPROVE_MIN_TOTAL_MIB)),
        suggested: false,
        place: None,
        engine_id: None,
        page: Some(format!("https://huggingface.co/{}", part.repo)),
        local_bytes: None,
        availability: Availability::Ready,
    };
    let normal = models_dir.join(LEGACY_IMAGE_DIR);
    if let Ok(bundle) = catalog.locate_in(base, places, images_dir, &normal) {
        entry.place = bundle.diffusion_model.parent().map(|dir| Place {
            path: dir.to_path_buf(),
            found_in: None,
        });
    } else {
        entry.availability = Availability::Download {
            bytes_left: entry.bytes_left(images_dir),
        };
    }
    Some(entry)
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;

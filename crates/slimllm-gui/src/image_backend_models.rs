//! Selects the picture model and imports folders through the shared Images runtime.

use std::sync::Arc;

use slimllm_image::{Catalog, Images};

use super::{ImageBackend, ImageReply};
use crate::image_state::ImageModel;
use crate::state::{GuiState, Reply};

fn rows(images: &Images) -> Vec<ImageModel> {
    let mut models = Vec::new();
    for catalog in Catalog::shipped().into_iter().flatten() {
        models.push(ImageModel {
            bytes: catalog.parts.iter().map(|part| part.bytes).sum(),
            installed: images.shipped_ready(&catalog.id),
            id: catalog.id,
            name: catalog.name,
            local: false,
        });
    }
    models.extend(images.local_models().into_iter().map(|model| {
        let installed = model.ready();
        let bytes = model.size_bytes();
        ImageModel {
            installed,
            id: model.id,
            name: model.name,
            bytes,
            local: true,
        }
    }));
    models
}

pub(super) fn refresh(images: &Images, state: &mut GuiState) {
    state.image.chosen_model = images.selected_model();
    state.image.models = rows(images);
    state.image.set_ready(images.ready());
}

impl ImageBackend {
    pub(super) fn choose_model(&self, state: &mut GuiState, id: Option<String>) {
        if state.image.switching_model {
            return;
        }
        state.image.switching_model = true;
        let (images, tx) = (Arc::clone(&self.images), self.tx.clone());
        let start = self.images_dir.clone();
        self.rt.spawn(async move {
            let selection = match id {
                Some(id) => Ok(Some(id)),
                None => {
                    let images = Arc::clone(&images);
                    tokio::task::spawn_blocking(move || {
                        let Some(folder) = crate::folder_dialog::pick_folder(&start) else {
                            return Ok(None);
                        };
                        let models = images.add_models(&folder).map_err(|err| err.to_string())?;
                        Ok(models.first().map(|model| model.id.clone()))
                    })
                    .await
                    .map_err(|err| err.to_string())
                    .and_then(|result| result)
                }
            };
            let error = match selection {
                Ok(Some(id)) => images
                    .select_model(id)
                    .await
                    .err()
                    .map(|err| err.to_string()),
                Ok(None) => None,
                Err(error) => Some(error),
            };
            tx.send(
                0,
                Reply::Image(ImageReply::ModelChoice {
                    selected: images.selected_model(),
                    models: rows(&images),
                    ready: images.ready(),
                    error,
                }),
            );
        });
    }
}

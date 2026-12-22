//! The real dependencies of [`Images`]: the image engine program, the real GPU and memory
//! probes. A missing model or engine is not an error here: the worker reports it at send time.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use slimllm_core::config::Config;
use slimllm_core::engine::handoff::{NvidiaSmi, SlimHost, TokioClock};
use slimllm_core::paths::AppPaths;
use slimllm_core::setup::{
    CudaSource, audio_gpu_status, find_image_engine, installed_cuda, parts, this_platform,
};

use crate::api::Variant;
use crate::bundle::{Catalog, ImageBundle};
use crate::error::{ImageError, Result};
use crate::improve::{ImproveCatalog, locate_improve};
use crate::ops::Images;
use crate::probe::RealProbe;
use crate::sd_engine::{EngineSetup, SdEngine};
use crate::upscale::RealEsrgan;
use crate::worker_types::{
    CudaCheck, ImageDeps, ProgramFinder, real_bundle_finder, real_improve_finder,
};

impl Images {
    /// Builds the real dependencies. `exe` is the slimllm program (the chat side is started
    /// from it); `config_path` is the config file SlimLLM was started with, if any. The model
    /// and the engine program are looked up when a job starts, not here.
    pub fn real_deps(
        paths: AppPaths,
        config: Config,
        config_path: Option<PathBuf>,
        idle_release: Duration,
        exe: PathBuf,
    ) -> Result<ImageDeps> {
        let models_dir = config
            .images
            .models_dir(paths.models_dir(), paths.install_dir());
        let exe_dir = exe.parent().map(PathBuf::from).unwrap_or_default();
        let parts = parts();
        Catalog::built_in()?;
        ImproveCatalog::built_in()?;
        let program_config = config.clone();
        let program_paths = paths.clone();
        let program_dir = exe_dir.clone();
        let engine_program: ProgramFinder = Arc::new(move || {
            find_image_engine(&program_config, &program_paths, parts, &program_dir)
        });
        let find_model = real_bundle_finder(&paths, &models_dir);
        let setup_program = Arc::clone(&engine_program);
        let (data_dir, log_file) = (
            paths.data_dir().to_path_buf(),
            paths.logs_dir().join("image-engine.log"),
        );
        let install_dir = paths.install_dir().to_path_buf();
        let setup_exe_dir = exe_dir.clone();
        let default_dir = paths.models_dir().join("Image");
        let images_dir = models_dir.clone();
        let setup = move |variant, bundle: Option<ImageBundle>| {
            let engine_program = setup_program().ok_or(ImageError::NeedsEngine)?;
            let bundle = match (variant, bundle) {
                (_, Some(bundle)) => bundle,
                (Variant::Normal, None) => find_model()?,
                (Variant::Improve, None) => locate_improve(&images_dir, &default_dir, &data_dir)?,
            };
            let generation = bundle.generation.clone();
            Ok(EngineSetup {
                engine_program,
                bundle,
                generation,
                data_dir: data_dir.clone(),
                log_file: log_file.clone(),
                exe_dir: setup_exe_dir.clone(),
                cuda_dir: installed_cuda(&install_dir, parts),
            })
        };
        let install_dir = paths.install_dir().to_path_buf();
        let cuda_ok: CudaCheck = Arc::new(move || {
            let status = audio_gpu_status(&install_dir, parts, &this_platform());
            if status.source == CudaSource::Missing {
                Err(status.missing.join(", "))
            } else {
                Ok(())
            }
        });
        let host = SlimHost {
            config: config.clone(),
            config_path,
            paths: paths.clone(),
            exe,
        };
        let improve_finder = real_improve_finder(&paths, &models_dir);
        let upscaler = Arc::new(RealEsrgan {
            folder: paths.models_dir().join("Image").join("upscale"),
        });
        Ok(ImageDeps {
            paths,
            config,
            engine: Box::new(SdEngine::new(Box::new(setup))),
            memory: Arc::new(RealProbe),
            host: Arc::new(host),
            gpu: Arc::new(NvidiaSmi),
            clock: Arc::new(TokioClock),
            idle_release,
            bundle_models_dir: models_dir,
            engine_program,
            cuda_ok,
            improve_finder,
            upscaler,
        })
    }
}

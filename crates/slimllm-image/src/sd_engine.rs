//! The real `ImageEngine`: one `sd-server` process plus its HTTP client
//! (the image design notes, "Process start" and "Follow").

use std::path::PathBuf;
use std::time::Instant;

use crate::api::{BoxFut, Cancel, ImageEngine, Picture, Progress, Request, Size, Variant};
use crate::bundle::{Generation, ImageBundle};
use crate::client::{Followed, SdClient};
use crate::error::{ImageError, Result};
use crate::plan::Plan;
use crate::server::ServerProcess;
use crate::server_args::{build_launch, free_port, new_key, prepare_run_dir, write_key};
use crate::wire::SubmitBody;

const STOPPED: &str = "the image engine stopped unexpectedly";
const WARM_UP_SIZE: Size = Size {
    width: 512,
    height: 512,
};

/// Everything the engine needs from the outside; the worker builds it.
#[derive(Clone, Debug)]
pub struct EngineSetup {
    pub engine_program: PathBuf,
    pub bundle: ImageBundle,
    /// The fixed per-picture settings (`Catalog::generation`).
    pub generation: Generation,
    pub data_dir: PathBuf,
    pub log_file: PathBuf,
    pub exe_dir: PathBuf,
    pub cuda_dir: Option<PathBuf>,
}

struct Running {
    generation: Generation,
    process: ServerProcess,
    client: SdClient,
    plan: Plan,
    variant: Variant,
    model_id: String,
}

/// Gives the setup for one process start (looked up again each time).
pub type SetupFn = Box<dyn Fn(Variant, Option<ImageBundle>) -> Result<EngineSetup> + Send>;

pub struct SdEngine {
    setup: SetupFn,
    running: Option<Running>,
}

impl SdEngine {
    #[must_use]
    pub fn new(setup: SetupFn) -> Self {
        SdEngine {
            setup,
            running: None,
        }
    }

    /// An engine that always starts with this setup.
    #[must_use]
    pub fn fixed(setup: EngineSetup) -> Self {
        Self::new(Box::new(move |_, _| Ok(setup.clone())))
    }

    async fn end(&mut self) {
        if let Some(running) = self.running.take() {
            let _ = running.process.stop().await;
        }
    }

    async fn start(
        &mut self,
        plan: &Plan,
        variant: Variant,
        bundle: Option<ImageBundle>,
    ) -> Result<()> {
        let setup = (self.setup)(variant, bundle)?;
        let run_dir = setup.data_dir.join("images").join("engine-run");
        prepare_run_dir(&run_dir)?;
        let key = new_key();
        let port = free_port()?;
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let launch = build_launch(
            &setup.engine_program,
            &setup.bundle,
            plan,
            &run_dir,
            port,
            setup.cuda_dir.as_deref(),
            &setup.exe_dir,
            &old_path,
        );
        write_key(&launch.key_file, &key)?;
        let process = ServerProcess::start(launch, key.clone(), &setup.log_file).await?;
        let client = SdClient::new(&process.base_url(), &key)?;
        self.running = Some(Running {
            generation: setup.generation,
            process,
            client,
            plan: plan.clone(),
            variant,
            model_id: setup.bundle.id,
        });
        Ok(())
    }

    fn prepare_model(
        &mut self,
        plan: &Plan,
        variant: Variant,
        bundle: Option<ImageBundle>,
    ) -> BoxFut<'_, Result<()>> {
        let plan = plan.clone();
        Box::pin(async move {
            if let Some(running) = self.running.as_mut()
                && running.plan == plan
                && running.variant == variant
                && bundle.as_ref().is_none_or(|b| b.id == running.model_id)
                && running.process.is_running()
            {
                return Ok(());
            }
            self.end().await;
            self.start(&plan, variant, bundle).await
        })
    }

    async fn run(
        &mut self,
        request: &Request,
        cancel: &Cancel,
        progress: &(dyn Fn(Progress) + Send + Sync),
    ) -> Result<Picture> {
        let started = Instant::now();
        let Some(running) = self.running.as_mut() else {
            return Err(ImageError::Engine("the image engine is not started".into()));
        };
        let body = SubmitBody::new(request, &running.generation);
        let outcome = match running.client.submit(&body).await {
            Ok(id) => running.client.follow(&id, cancel, progress).await,
            Err(error) => Err(error),
        };
        match outcome {
            Ok(Followed::Done(png)) => Ok(Picture {
                png,
                size: request.size,
                seconds: started.elapsed().as_secs_f32(),
            }),
            Ok(Followed::Failed(message)) => Err(ImageError::Engine(message)),
            Err(ImageError::Engine(message)) if message == "did not stop" => {
                self.end().await;
                Err(ImageError::Engine(message))
            }
            Err(ImageError::Cancelled) => Err(ImageError::Cancelled),
            Err(error) => {
                if running.process.is_running() {
                    Err(error)
                } else {
                    Err(ImageError::Engine(STOPPED.into()))
                }
            }
        }
    }
}

impl ImageEngine for SdEngine {
    /// `sd-server` reads the weights only when it first draws (its `--eager-load` did not
    /// change that), so this draws one small picture in one step and drops it.
    fn warm_up<'a>(&'a mut self, cancel: &'a Cancel) -> BoxFut<'a, Result<()>> {
        Box::pin(async move {
            let Some(running) = self.running.as_mut() else {
                return Err(ImageError::Engine("the image engine is not started".into()));
            };
            let normal = running.generation.clone();
            running.generation.steps = 1;
            running.generation.custom_sigmas = Vec::new();
            let request = Request {
                prompt: "a plain grey square".into(),
                refs: Vec::new(),
                size: WARM_UP_SIZE,
                seed: 1,
            };
            let drawn = self.run(&request, cancel, &|_| {}).await;
            if let Some(running) = self.running.as_mut() {
                running.generation = normal;
            }
            drawn.map(|_| ())
        })
    }

    fn prepare(&mut self, plan: &Plan, variant: Variant) -> BoxFut<'_, Result<()>> {
        self.prepare_model(plan, variant, None)
    }

    fn prepare_bundle(
        &mut self,
        plan: &Plan,
        variant: Variant,
        bundle: &ImageBundle,
    ) -> BoxFut<'_, Result<()>> {
        self.prepare_model(plan, variant, Some(bundle.clone()))
    }

    fn generate<'a>(
        &'a mut self,
        request: &'a Request,
        cancel: &'a Cancel,
        progress: &'a (dyn Fn(Progress) + Send + Sync),
    ) -> BoxFut<'a, Result<Picture>> {
        Box::pin(async move { self.run(request, cancel, progress).await })
    }

    fn child(&self) -> Option<(u32, String)> {
        let pid = self.running.as_ref()?.process.pid()?;
        Some((pid, "sd-server".into()))
    }

    fn stop(&mut self) -> BoxFut<'_, ()> {
        Box::pin(async move { self.end().await })
    }
}

/// True when the failure looks like the engine ran out of memory (or died doing so), so the
/// caller may retry with a smaller plan.
#[must_use]
pub fn is_out_of_memory(error: &ImageError) -> bool {
    let ImageError::Engine(message) = error else {
        return false;
    };
    let text = message.to_lowercase();
    text.contains("memory")
        || text.contains("weight preparation")
        || text.contains("prompt encoding failed")
        || text == STOPPED
}

#[cfg(test)]
#[path = "sd_engine_tests.rs"]
mod sd_engine_tests;

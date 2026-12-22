//! Rules 4 and 6 of the worker: keep or restart the engine, run the job, and try once more
//! with less memory when the engine runs out (the image design notes "Running out of memory").

use std::sync::Arc;

use slimllm_core::engine::handoff;

use crate::api::{Cancel, Picture, Progress, Request, Size, Variant};
use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::plan::{Memory, Plan, Strategy, keep, plan, plan_shared, smaller};
use crate::sd_engine::is_out_of_memory;
use crate::worker::Worker;

/// Above this many pixels a failure is blamed on the picture size.
const BIG_PIXELS: u64 = 1_100_000;

impl Worker {
    /// Rules 3 and 4: own the lease, plan, prepare, generate (once more if memory ran out).
    pub(crate) async fn make(
        &mut self,
        request: &Request,
        bundle: &ImageBundle,
        cancel: &Cancel,
        variant: Variant,
    ) -> Result<(Picture, Plan)> {
        self.own_lease(&bundle.id).await?;
        let memory = self.read_memory()?;
        let (chosen, memory) = self.choose(memory, variant, bundle).await?;
        self.start(&chosen, &memory, variant, bundle).await?;
        match self.generate(request, cancel).await {
            Err(error) if is_out_of_memory(&error) && !cancel.is_cancelled() => {
                self.retry_smaller(request, cancel, &chosen, variant, bundle)
                    .await
            }
            other => other.map(|picture| (picture, chosen)),
        }
    }

    pub(crate) fn read_memory(&self) -> Result<Memory> {
        self.deps
            .memory
            .read()
            .ok_or_else(crate::probe::memory_unavailable)
    }

    fn plan_memory(&self, memory: &Memory, variant: Variant) -> Result<Plan> {
        if variant == Variant::Normal && self.deps.memory.uses_unified_memory() {
            plan_shared(memory)
        } else {
            plan(memory)
        }
    }

    /// Keep the running engine when it is the wanted variant and its plan still fits, else stop
    /// it and plan afresh.
    pub(crate) async fn choose(
        &mut self,
        mut memory: Memory,
        variant: Variant,
        bundle: &ImageBundle,
    ) -> Result<(Plan, Memory)> {
        if self
            .running_model
            .as_ref()
            .is_some_and(|(current, id)| *current == variant && id == &bundle.id)
            && let (Some(running), Some((pid, _))) = (&self.running_plan, self.deps.engine.child())
        {
            let own = self.deps.memory.process_vram_mib(pid);
            if keep(running, memory.vram_free_mib, own) {
                return Ok((running.clone(), memory));
            }
        }
        if self.deps.engine.child().is_some() {
            self.deps.engine.stop().await;
            self.running_plan = None;
            memory = self.deps.memory.read().unwrap_or(memory);
        }
        let chosen = self.plan_memory(&memory, variant)?;
        Ok((chosen, memory))
    }

    /// Starts the engine with `chosen`. `prepare` does nothing for an engine that already runs
    /// it, and starts one that died while idle.
    pub(crate) async fn start(
        &mut self,
        chosen: &Plan,
        memory: &Memory,
        variant: Variant,
        bundle: &ImageBundle,
    ) -> Result<()> {
        self.running_plan = None;
        self.running_model = None;
        self.deps
            .engine
            .prepare_bundle(chosen, variant, bundle)
            .await?;
        self.running_plan = Some(chosen.clone());
        self.running_model = Some((variant, bundle.id.clone()));
        self.update(|s| {
            s.plan = Some(chosen.clone());
            s.memory = Some(memory.clone());
            s.loaded = true;
        });
        if let Some((pid, name)) = self.deps.engine.child() {
            handoff::set_child(&self.deps.paths, pid, &name)
                .map_err(|e| ImageError::GpuBusy(e.to_string()))?;
        }
        Ok(())
    }

    async fn generate(&mut self, request: &Request, cancel: &Cancel) -> Result<Picture> {
        let status_tx = Arc::clone(&self.status_tx);
        let on_progress = move |progress: Progress| {
            status_tx.send_modify(|s| {
                let floor = s.progress.map_or(0, |p| p.percent);
                s.progress = Some(Progress {
                    percent: progress.percent.max(floor),
                    ..progress
                });
            });
        };
        self.deps
            .engine
            .generate(request, cancel, &on_progress)
            .await
    }

    /// Once per job: stop, probe, plan smaller, and run the same request again.
    async fn retry_smaller(
        &mut self,
        request: &Request,
        cancel: &Cancel,
        failed: &Plan,
        variant: Variant,
        bundle: &ImageBundle,
    ) -> Result<(Picture, Plan)> {
        self.deps.engine.stop().await;
        self.running_plan = None;
        // A forced release kills the engine too: never start it again without the lease.
        if !self.lease_is_ours() {
            return Err(ImageError::GpuBusy(
                "The graphics card was released while this picture was being made.".into(),
            ));
        }
        let memory = self.read_memory()?;
        let fresh = self.plan_memory(&memory, variant)?;
        let next = if fresh.strategy != Strategy::Resident && fresh.budget_mib < failed.budget_mib {
            fresh
        } else {
            smaller(failed, &memory).ok_or(ImageError::TooLittleVram {
                free_mib: memory.vram_free_mib,
            })?
        };
        self.start(&next, &memory, variant, bundle).await?;
        match self.generate(request, cancel).await {
            Ok(picture) => Ok((picture, next)),
            Err(error) if is_out_of_memory(&error) && !cancel.is_cancelled() => {
                self.deps.engine.stop().await;
                self.running_plan = None;
                let Size { width, height } = request.size;
                if u64::from(width) * u64::from(height) > BIG_PIXELS {
                    Err(ImageError::TooBig { width, height })
                } else {
                    let free_mib = self.deps.memory.read().map_or(0, |m| m.vram_free_mib);
                    Err(ImageError::TooLittleVram { free_mib })
                }
            }
            Err(error) => Err(error),
        }
    }
}

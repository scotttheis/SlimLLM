//! Memory tiers on the real engine (card 19.54, IMAGE_DESIGN `### Checking the tiers`).
//! A tier is a made-up memory reading run through `plan()`; the plan then runs on the real
//! card. All `#[ignore]`; run one at a time (`-j 1`). Rows go to `C:\SlimLLM-test\build\19.54\tiers.tsv`.
mod common;
use common::psnr;
use common::real::{engine_setup, golden_dir, golden_files, refs_of, row};
use slimllm_core::gpu_memory::GpuMemory;
use slimllm_image::plan::plan;
use slimllm_image::sd_engine::SdEngine;
use slimllm_image::{Cancel, ImageEngine, Memory, MemoryProbe, Plan, Request, Strategy, Variant};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const TSV: &str = r"C:\SlimLLM-test\build\19.54\tiers.tsv";
const HEADER: &str = "tier\tstrategy\tbudget_mib\tfile\tseconds\tpsnr\tpeak_vram_mib\tpeak_ram_mib";

struct Measured {
    file: String,
    is_edit: bool,
    seconds: f64,
    psnr: f64,
    peak_vram: u32,
}

/// Peak working set of `pid` in MiB, 0 when it cannot be read.
fn ram_peak_mib(pid: u32) -> u64 {
    let cmd = format!("(Get-Process -Id {pid}).PeakWorkingSet64");
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &cmd])
        .output();
    out.ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .map_or(0, |bytes| bytes / (1024 * 1024))
}

fn append(rows: &[String]) {
    let path = std::path::Path::new(TSV);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    let new = !path.exists();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("tsv");
    if new {
        writeln!(f, "{HEADER}").expect("header");
    }
    for r in rows {
        writeln!(f, "{r}").expect("row");
    }
}

fn strategy_name(s: Strategy) -> &'static str {
    match s {
        Strategy::Resident => "resident",
        Strategy::Staged => "staged",
        Strategy::StagedFromDisk => "staged_from_disk",
    }
}

async fn run_tier(name: &str, memory: Memory, expected: Option<Plan>) {
    let chosen = plan(&memory).expect("plan");
    if let Some(want) = expected {
        assert_eq!(chosen, want, "{name}: plan");
    }
    run_plan(name, &memory, &chosen).await;
}

async fn run_plan(name: &str, memory: &Memory, chosen: &Plan) {
    let golden = golden_dir();
    let data = tempfile::tempdir().expect("tempdir");
    let mut engine = SdEngine::fixed(engine_setup(data.path()));
    let mut measured = Vec::new();
    let mut pid = 0;
    let mut failure = None;
    if let Err(e) = engine.prepare(chosen, Variant::Normal).await {
        failure = Some(format!("prepare: {e}"));
    } else {
        pid = engine.child().map_or(0, |(p, _)| p);
    }
    if failure.is_none() {
        for file in golden_files(&golden) {
            let r = row(&golden, &file);
            let request = Request {
                prompt: r.prompt.clone(),
                refs: refs_of(&golden, &r),
                size: r.size,
                seed: r.seed,
            };
            let stop = Arc::new(AtomicBool::new(false));
            let peak = Arc::new(AtomicU32::new(0));
            let sampler = {
                let (stop, peak) = (stop.clone(), peak.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        if let Some(g) = GpuMemory::read() {
                            peak.fetch_max(g.tree_mb(pid), Ordering::Relaxed);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                })
            };
            let start = std::time::Instant::now();
            let made = engine.generate(&request, &Cancel::new(), &|_| {}).await;
            let seconds = start.elapsed().as_secs_f64();
            stop.store(true, Ordering::Relaxed);
            let _ = sampler.join();
            match made {
                Ok(pic) => {
                    let want = std::fs::read(golden.join(&file)).expect("golden");
                    measured.push(Measured {
                        is_edit: r.input.is_some(),
                        seconds,
                        psnr: psnr(&pic.png, &want),
                        peak_vram: peak.load(Ordering::Relaxed),
                        file,
                    });
                }
                Err(e) => {
                    failure = Some(format!("{file}: {e}"));
                    break;
                }
            }
        }
    }
    let ram = if pid == 0 { 0 } else { ram_peak_mib(pid) };
    engine.stop().await;
    let rows: Vec<String> = measured
        .iter()
        .map(|m| {
            format!(
                "{name}\t{}\t{}\t{}\t{:.1}\t{:.2}\t{}\t{ram}",
                strategy_name(chosen.strategy),
                chosen.budget_mib,
                m.file,
                m.seconds,
                m.psnr,
                m.peak_vram
            )
        })
        .collect();
    append(&rows);
    for r in &rows {
        println!("{r}");
    }
    assert!(failure.is_none(), "{name}: {failure:?}");
    assert_eq!(
        measured.len(),
        golden_files(&golden).len(),
        "{name}: pictures"
    );
    for m in &measured {
        let min = if m.is_edit {
            35.0
        } else if chosen.budget_mib >= 10240 {
            60.0
        } else {
            45.0
        };
        assert!(
            m.psnr >= min,
            "{name} {}: PSNR {:.2} < {min}",
            m.file,
            m.psnr
        );
        assert!(m.peak_vram > 0, "{name} {}: no graphics reading", m.file);
        assert!(
            m.peak_vram <= memory.vram_free_mib,
            "{name} {}: peak {} > free {}",
            m.file,
            m.peak_vram,
            memory.vram_free_mib
        );
    }
}

fn mem(total: u32, free: u32, ram: u32) -> Memory {
    Memory {
        vram_total_mib: total,
        vram_free_mib: free,
        ram_free_mib: ram,
    }
}

fn staged(budget_mib: u32) -> Option<Plan> {
    Some(Plan {
        strategy: Strategy::Staged,
        budget_mib,
    })
}

mod real_tiers {
    use super::*;

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t24() {
        run_tier("24", mem(24576, 20480, 32000), staged(18944)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t16() {
        run_tier("16", mem(16384, 15360, 32000), staged(13824)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t12() {
        run_tier("12", mem(12288, 11264, 32000), staged(9728)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t8() {
        run_tier("8", mem(8192, 7270, 32000), staged(5632)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t16_busy() {
        run_tier("16-busy", mem(16384, 6144, 32000), staged(4608)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t8_ram16() {
        let want = Plan {
            strategy: Strategy::StagedFromDisk,
            budget_mib: 5632,
        };
        run_tier("8-ram16", mem(8192, 7270, 16384), Some(want)).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn t24_empty() {
        let Some(real) = slimllm_image::probe::RealProbe.read() else {
            println!("24-empty: not run (no reading)");
            return;
        };
        match plan(&real) {
            Ok(p) if p.strategy == Strategy::Resident => run_plan("24-empty", &real, &p).await,
            other => println!("24-empty: not run ({other:?})"),
        }
    }
}

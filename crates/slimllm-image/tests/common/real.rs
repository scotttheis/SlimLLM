//! Shared pieces of the real-engine tests (`real_engine.rs`, `real_tiers.rs`).
#![allow(dead_code)]
use slimllm_image::sd_engine::EngineSetup;
use slimllm_image::{Catalog, RefPicture, Size, find_bundle};
use std::path::{Path, PathBuf};

pub fn env_path(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| PathBuf::from(default), PathBuf::from)
}

pub struct Row {
    pub prompt: String,
    pub seed: u32,
    pub size: Size,
    pub input: Option<String>,
}

pub fn row(golden: &Path, file: &str) -> Row {
    let text = std::fs::read_to_string(golden.join("manifest.tsv")).expect("manifest");
    for line in text.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() > 5 && c[0] == file {
            return Row {
                prompt: c[1].trim().to_string(),
                seed: c[2].parse().expect("seed"),
                size: Size {
                    width: c[3].parse().expect("w"),
                    height: c[4].parse().expect("h"),
                },
                input: (c[5] != "-").then(|| c[5].to_string()),
            };
        }
    }
    panic!("no manifest row {file}");
}

pub fn size_of(png: &[u8]) -> Size {
    let img = image::load_from_memory(png).expect("decode");
    Size {
        width: img.width(),
        height: img.height(),
    }
}

/// The golden folder (`SLIMLLM_GOLDEN` or the default).
pub fn golden_dir() -> PathBuf {
    env_path("SLIMLLM_GOLDEN", r"C:\SlimLLM-test\img\golden\sdcpp")
}

/// File names of all pictures in the golden manifest, in order.
pub fn golden_files(golden: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(golden.join("manifest.tsv")).expect("manifest");
    text.lines()
        .skip(1)
        .filter_map(|l| l.split('\t').next())
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect()
}

/// The input picture of a row as a reference (edits), none for new pictures.
pub fn refs_of(golden: &Path, row: &Row) -> Vec<RefPicture> {
    match &row.input {
        Some(name) => {
            let png = std::fs::read(golden.join(name)).expect("input picture");
            vec![RefPicture {
                size: size_of(&png),
                png,
            }]
        }
        None => Vec::new(),
    }
}

/// Engine setup with the real program and model folder; `data` holds the run folder and log.
pub fn engine_setup(data: &Path) -> EngineSetup {
    let program = env_path(
        "SLIMLLM_SD_SERVER",
        r"C:\SlimLLM-test\img\sdcpp\bin\sd-server.exe",
    );
    let models = env_path("SLIMLLM_IMAGE_MODELS", r"C:\Models\Image");
    EngineSetup {
        exe_dir: program.parent().expect("exe dir").to_path_buf(),
        engine_program: program,
        bundle: find_bundle(&models).expect("bundle"),
        generation: Catalog::built_in().expect("catalog").generation,
        data_dir: data.to_path_buf(),
        log_file: data.join("engine.log"),
        cuda_dir: None,
    }
}

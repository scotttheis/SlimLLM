use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::bundle::ImageBundle;
use crate::plan::{Plan, Strategy};
use crate::server_args::*;

fn bundle(vision: bool) -> ImageBundle {
    ImageBundle {
        generation: crate::Catalog::built_in().unwrap().generation,
        id: "b".into(),
        dir: PathBuf::from("m/b"),
        diffusion_model: PathBuf::from("m/b/d.gguf"),
        vae: PathBuf::from("m/b/v.safetensors"),
        llm: PathBuf::from("m/b/te"),
        llm_vision: vision.then(|| PathBuf::from("m/b/te/vision.gguf")),
        lora_dir: PathBuf::from("m/b"),
        lora_file: "l.safetensors".into(),
    }
}

fn launch(plan: &Plan, vision: bool, cuda: Option<&Path>) -> Launch {
    build_launch(
        Path::new("sd-server"),
        &bundle(vision),
        plan,
        Path::new("data/engine-run"),
        4321,
        cuda,
        Path::new("exe"),
        &OsString::from("old"),
    )
}

fn plan(strategy: Strategy, budget_mib: u32) -> Plan {
    Plan {
        strategy,
        budget_mib,
    }
}

fn base() -> Vec<String> {
    let run = Path::new("data/engine-run");
    let t = |p: PathBuf| p.to_string_lossy().into_owned();
    [
        "--listen-ip",
        "127.0.0.1",
        "--listen-port",
        "4321",
        "--api-key-file",
        &t(run.join("key.txt")),
        "--output-dir",
        &t(run.to_path_buf()),
        "--serve-html-path",
        &t(run.join("blank.txt")),
        "--no-media-view",
        "--log-level",
        "info",
        "--max-pending-jobs",
        "1",
        "--completed-ttl-seconds",
        "60",
        "--diffusion-model",
        &t(PathBuf::from("m/b/d.gguf")),
        "--vae",
        &t(PathBuf::from("m/b/v.safetensors")),
        "--llm",
        &t(PathBuf::from("m/b/te")),
        "--lora-model-dir",
        &t(PathBuf::from("m/b")),
    ]
    .into_iter()
    .chain(cfg!(all(target_os = "macos", target_arch = "aarch64")).then_some("--vae-tiling"))
    .map(str::to_owned)
    .collect()
}

#[test]
fn resident_has_no_memory_flags() {
    let l = launch(&plan(Strategy::Resident, 0), false, None);
    assert_eq!(l.args, base());
    assert_eq!(l.port, 4321);
    assert_eq!(l.key_file, Path::new("data/engine-run").join("key.txt"));
}

#[test]
fn staged_and_disk_flags_come_last() {
    let l = launch(&plan(Strategy::Staged, 5888), false, None);
    let mut want = base();
    want.extend(["--offload-to-cpu", "--max-vram", "5.75"].map(String::from));
    assert_eq!(l.args, want);
    let l = launch(&plan(Strategy::StagedFromDisk, 5888), false, None);
    want.extend(["--params-backend", "te=disk"].map(String::from));
    assert_eq!(l.args, want);
}

#[test]
fn never_verbose_and_tiling_only_on_apple_silicon() {
    for s in [
        Strategy::Resident,
        Strategy::Staged,
        Strategy::StagedFromDisk,
    ] {
        let l = launch(&plan(s, 4096), true, None);
        assert!(!l.args.iter().any(|a| a == "-v"));
        assert_eq!(
            l.args.iter().any(|a| a == "--vae-tiling"),
            cfg!(all(target_os = "macos", target_arch = "aarch64"))
        );
    }
}

#[test]
fn vision_only_when_set() {
    let p = plan(Strategy::Resident, 0);
    assert!(
        !launch(&p, false, None)
            .args
            .contains(&"--llm_vision".into())
    );
    let a = launch(&p, true, None).args;
    let i = a.iter().position(|x| x == "--llm_vision").unwrap();
    assert_eq!(a[i - 2], "--llm");
    assert!(a[i + 1].ends_with("vision.gguf"));
}

#[test]
fn path_order() {
    let p = plan(Strategy::Resident, 0);
    let l = launch(&p, false, Some(Path::new("cuda")));
    let got: Vec<PathBuf> = std::env::split_paths(&l.env_path).collect();
    assert_eq!(got, ["cuda", "exe", "old"].map(PathBuf::from));
    let l = launch(&p, false, None);
    let got: Vec<PathBuf> = std::env::split_paths(&l.env_path).collect();
    assert_eq!(got, ["exe", "old"].map(PathBuf::from));
}

#[test]
fn prepare_empties_and_writes_blank() {
    let tmp = tempfile::tempdir().unwrap();
    let run = tmp.path().join("engine-run");
    std::fs::create_dir_all(run.join("sub")).unwrap();
    std::fs::write(run.join("a.png"), "x").unwrap();
    std::fs::write(run.join("sub/b"), "x").unwrap();
    prepare_run_dir(&run).unwrap();
    let names: Vec<_> = std::fs::read_dir(&run).unwrap().collect();
    assert_eq!(names.len(), 1);
    assert_eq!(
        std::fs::read_to_string(run.join("blank.txt")).unwrap(),
        "SlimLLM image engine"
    );
}

#[test]
fn prepare_creates_missing_and_refuses_other_names() {
    let tmp = tempfile::tempdir().unwrap();
    prepare_run_dir(&tmp.path().join("new/engine-run")).unwrap();
    let other = tmp.path().join("precious");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep"), "x").unwrap();
    assert!(prepare_run_dir(&other).is_err());
    assert!(other.join("keep").exists());
}

#[test]
fn keys_and_port() {
    let (a, b) = (new_key(), new_key());
    assert_ne!(a, b);
    assert_eq!(a.len(), 64);
    assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("key.txt");
    write_key(&f, &a).unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), a);
    assert_ne!(free_port().unwrap(), 0);
}

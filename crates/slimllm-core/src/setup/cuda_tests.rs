use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use super::*;
use crate::setup::parts;

fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, text) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn the_cuda_parts_are_pinned_to_nvidia_and_to_the_build_toolkit() {
    let parts = parts();
    // The libraries must be the CUDA version slimllm.exe was built with.
    #[cfg(windows)]
    {
        let cuda = &parts.cuda;
        let config = include_str!("../../../../.cargo/config.toml");
        assert!(
            config.contains(&format!(
                "CUDA/v{}",
                cuda.version.rsplit_once('.').unwrap().0
            )),
            "parts.toml cuda.version {} does not match .cargo/config.toml CUDA_PATH",
            cuda.version
        );
    }
    let windows = parts.cuda_assets("windows-x86_64");
    assert_eq!(windows.len(), 2, "cuBLAS and cuRAND");
    for asset in windows {
        assert_eq!(asset.sha256.len(), 64, "{}", asset.file);
        assert!(asset.bytes > 1_000_000);
        assert!(
            asset.urls[0].starts_with("https://developer.download.nvidia.com/compute/cuda/redist/")
        );
        assert!(asset.urls[0].ends_with(&asset.file));
    }
    // Measured 2026-12-08: 459 MB. Over 1 GB would need the user's say (the project plan 18.5).
    let total: u64 = parts.cuda.assets.iter().map(|a| a.bytes).sum();
    assert!(total < 1_000_000_000, "{total}");
    assert!(parts.cuda_assets("linux-x86_64").is_empty());
}

#[test]
fn only_the_listed_libraries_are_unpacked_and_flat() {
    let temp = tempfile::tempdir().unwrap();
    let blas = temp.path().join("blas.zip");
    let rand = temp.path().join("rand.zip");
    std::fs::write(
        &blas,
        archive(&[
            ("libcublas-archive/bin/cublas64_12.dll", "blas"),
            ("libcublas-archive/bin/cublasLt64_12.dll", "blaslt"),
            ("libcublas-archive/bin/nvblas64_12.dll", "nvblas"),
            ("libcublas-archive/lib/x64/cublas.lib", "lib"),
            ("libcublas-archive/LICENSE", "licence"),
        ]),
    )
    .unwrap();
    std::fs::write(
        &rand,
        archive(&[("libcurand-archive/bin/curand64_10.dll", "rand")]),
    )
    .unwrap();
    let data = temp.path().join("data");
    let dir = cuda_dir(&data, parts());
    assert_eq!(installed_cuda(&data, parts()), None);
    unpack_cuda(&[blas, rand], &dir, "12.6.0", &parts().cuda.files).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "cublas64_12.dll",
            "cublasLt64_12.dll",
            "curand64_10.dll",
            "slimllm-engine.json"
        ]
    );
    assert_eq!(installed_cuda(&data, parts()), Some(dir.clone()));
    let status = audio_gpu_status(&data, parts(), "windows-x86_64");
    assert_eq!(status.source, CudaSource::Installed);
    assert_eq!(status.download_bytes, 0);
    assert!(status.missing.is_empty());
    // A library removed by hand: no longer counted as installed.
    std::fs::remove_file(dir.join("curand64_10.dll")).unwrap();
    assert_eq!(installed_cuda(&data, parts()), None);
}

#[test]
fn an_archive_without_a_listed_library_installs_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let blas = temp.path().join("blas.zip");
    std::fs::write(&blas, archive(&[("bin/cublas64_12.dll", "blas")])).unwrap();
    let dir = temp.path().join("cuda").join("12.6.0");
    let error = unpack_cuda(&[blas], &dir, "12.6.0", &parts().cuda.files).unwrap_err();
    assert!(error.to_string().contains("cublasLt64_12.dll"), "{error}");
    assert!(!dir.exists());
}

#[test]
fn missing_libraries_offer_the_download_on_windows_only() {
    let temp = tempfile::tempdir().unwrap();
    let status = audio_gpu_status(temp.path(), parts(), "windows-x86_64");
    assert_eq!(status.version, parts().cuda.version);
    match status.source {
        // This PC may have the CUDA toolkit on PATH: then nothing is offered.
        CudaSource::Found => assert_eq!(status.download_bytes, 0),
        CudaSource::Missing => {
            assert!(std::env::consts::OS == "windows");
            assert!(!status.missing.is_empty());
            assert_eq!(status.download_bytes, 459_116_704);
            assert!(status.download_available);
        }
        CudaSource::Installed => panic!("nothing was installed"),
    }
    let other = audio_gpu_status(temp.path(), parts(), "linux-x86_64");
    assert!(!other.download_available);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_audio_gpu_uses_system_metal_libraries() {
    let temp = tempfile::tempdir().unwrap();
    let status = audio_gpu_status(temp.path(), parts(), &crate::setup::this_platform());
    assert_eq!(status.source, CudaSource::Found);
    assert_eq!(status.version, "Metal");
    assert!(status.missing.is_empty());
    assert_eq!(status.download_bytes, 0);
    assert!(!status.download_available);
}

#[test]
fn the_audio_gpu_steps_have_plain_words() {
    let step = |stage| crate::setup::Step {
        stage,
        progress: crate::download::Progress {
            file: "x".into(),
            files_done: 0,
            files_total: 2,
            bytes_done: 100_000_000,
            bytes_total: 459_116_704,
        },
    };
    assert_eq!(
        step(crate::setup::Stage::AudioGpu).words(),
        "Downloading NVIDIA's graphics card libraries for Audio: 100 MB of 459 MB"
    );
    assert_eq!(
        step(crate::setup::Stage::AudioGpuUnpacking).words(),
        "Unpacking NVIDIA's graphics card libraries"
    );
}

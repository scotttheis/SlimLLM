//! NVIDIA's CUDA libraries that `slimllm.exe` loads only when Audio first uses the GPU
//! (`/DELAYLOAD` in `crates/slimllm-cli/build.rs`, task 18.1). If one is missing at that
//! moment Windows ends the program, so Audio asks [`missing`] first and says what is wrong.
//! When setup installed NVIDIA's libraries into the install folder (task 18.5), they are loaded
//! from there first, by full path; the delay-load then finds them already loaded by name.

use std::path::Path;

/// The delay-loaded libraries; the same list as `crates/slimllm-cli/build.rs`. The fourth CUDA
/// library, `cudart64_12.dll`, is loaded at start and ships beside the program.
pub const DELAY_LOADED: [&str; 3] = ["nvcuda.dll", "cublas64_12.dll", "curand64_10.dll"];

/// Whether this computer has a graphics card driver SlimLLM can use: NVIDIA's, or Metal on a
/// Mac. Only looks for the driver, once; nothing is loaded. `SLIMLLM_GRAPHICS_CARD=0` or `1`
/// answers instead, for trying the other kind of computer (the tests run with `1`).
#[must_use]
pub fn graphics_card_ready() -> bool {
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READY.get_or_init(|| match std::env::var("SLIMLLM_GRAPHICS_CARD").as_deref() {
        Ok("0") => false,
        Ok("1") => true,
        _ => driver_found(),
    })
}

fn driver_found() -> bool {
    #[cfg(windows)]
    {
        crate::setup::found_where_windows_looks("nvcuda.dll")
    }
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // The driver's own file, or the card Windows lends to WSL.
        ["/proc/driver/nvidia/version", "/dev/dxg"]
            .iter()
            .any(|path| Path::new(path).exists())
    }
}

/// The libraries Windows cannot load. `install_dir` is the folder for engines and models: its installed copy
/// (`setup::installed_cuda`) wins over the usual places (the program's folder, System32,
/// PATH). Each one found stays loaded, so the later delay-load uses the same file.
/// Empty on other systems, where these libraries are linked normally.
#[must_use]
pub fn missing(install_dir: &Path) -> Vec<&'static str> {
    #[cfg(windows)]
    {
        use windows::Win32::System::LibraryLoader::LoadLibraryW;
        use windows::core::HSTRING;
        let parts = crate::setup::parts();
        if let Some(dir) = crate::setup::installed_cuda(install_dir, parts) {
            preload(&dir, &parts.cuda.files);
        }
        DELAY_LOADED
            .iter()
            .copied()
            // SAFETY: loading a library by name runs its start code, exactly what the
            // delay-load would do moments later; the handle is kept on purpose.
            .filter(|name| unsafe { LoadLibraryW(&HSTRING::from(*name)) }.is_err())
            .collect()
    }
    #[cfg(not(windows))]
    {
        let _ = install_dir;
        Vec::new()
    }
}

/// Loads each library of the installed copy by full path. Its own imports (cuBLAS needs
/// cuBLASLt) are looked for in that folder first.
#[cfg(windows)]
fn preload(dir: &Path, files: &[String]) {
    use windows::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    use windows::core::HSTRING;
    for file in files {
        let path = dir.join(file);
        // SAFETY: as in `missing`; the handle is kept so the delay-load reuses this copy.
        let loaded = unsafe {
            LoadLibraryExW(
                &HSTRING::from(path.as_os_str()),
                None,
                LOAD_WITH_ALTERED_SEARCH_PATH,
            )
        };
        if let Err(error) = loaded {
            tracing::warn!("cannot load {}: {error}", path.display());
        }
    }
}

/// `missing` as a plain-words error for Audio, or `Ok` when every library is there.
pub fn check(install_dir: &Path) -> Result<(), String> {
    let missing = missing(install_dir);
    if missing.is_empty() {
        return Ok(());
    }
    if missing == ["nvcuda.dll"] {
        return Err(
            "speaking on the graphics card needs the NVIDIA driver (nvcuda.dll could not be \
             found). Install or update the NVIDIA driver, or choose the CPU for Audio"
                .to_owned(),
        );
    }
    let size = crate::setup::size_words(
        crate::setup::parts()
            .cuda_assets(&crate::setup::this_platform())
            .iter()
            .map(|a| a.bytes)
            .sum(),
    );
    Err(format!(
        "speaking on the graphics card needs NVIDIA's CUDA libraries, and {} could not be \
         found. Download them once ({size}) with the Download button under Audio's Run on \
         choice, `slimllm setup --audio-gpu`, or MCP setup_install with audio_gpu; or choose \
         the CPU for Audio",
        missing.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_list_matches_the_build_script() {
        let build = include_str!("../../slimllm-cli/build.rs");
        for dll in super::DELAY_LOADED {
            assert!(
                build.contains(&format!("\"{dll}\"")),
                "{dll} not delay-loaded"
            );
        }
        let list = build.split("const DELAY_LOADED").nth(1).unwrap();
        assert_eq!(list.matches(".dll\"").count(), super::DELAY_LOADED.len());
    }

    #[test]
    fn setup_installs_every_delay_loaded_library_but_the_driver() {
        let files = &crate::setup::parts().cuda.files;
        for dll in super::DELAY_LOADED.iter().filter(|d| **d != "nvcuda.dll") {
            assert!(files.iter().any(|f| f == dll), "{dll} is not installed");
        }
        // cuBLAS loads cuBLASLt from its own folder.
        assert!(files.iter().any(|f| f == "cublasLt64_12.dll"));
    }

    #[test]
    fn a_missing_library_is_named() {
        // On this build machine they exist or not; either way the answer is consistent.
        let temp = tempfile::tempdir().unwrap();
        let missing = super::missing(temp.path());
        match super::check(temp.path()) {
            Ok(()) => assert!(missing.is_empty()),
            Err(text) => assert!(missing.iter().all(|dll| text.contains(dll))),
        }
    }
}

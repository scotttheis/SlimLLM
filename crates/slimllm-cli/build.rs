//! Puts the SlimLLM icon inside the Windows exes, so shortcuts, Explorer and the taskbar show
//! it. The compiled resource file is written here (no rc.exe, no image file): the MSVC linker
//! takes a `.res` file directly.

include!("../slimllm-gui/src/app_icon_art.rs");

const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../slimllm-gui/src/app_icon_art.rs");
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let path = std::path::Path::new(&var("OUT_DIR")).join("icon.res");
    std::fs::write(&path, resource_file()).expect("write icon.res");
    println!("cargo:rustc-link-arg-bins={}", path.display());
    // The speech engines link NVIDIA's CUDA libraries directly (candle forces it). Loaded at
    // start, they stop `slimllm.exe` from opening at all on a computer without the CUDA
    // toolkit, so first-run setup (task 18.1) could never run there. Delay-loaded, they load
    // the first time Audio uses the GPU; `slimllm_core::cuda_libs` checks them before that,
    // so a missing one gives a message instead of a crash. Keep this list and
    // `cuda_libs::DELAY_LOADED` the same. `cudart64_12.dll` cannot wait: candle's nvcc-built
    // kernels register themselves with it before `main` runs, so the release ships that one
    // small file (0.5 MB) beside the program.
    for dll in DELAY_LOADED {
        println!("cargo:rustc-link-arg-bin=slimllm=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-arg-bin=slimllm=delayimp.lib");
}

const DELAY_LOADED: [&str; 3] = ["nvcuda.dll", "cublas64_12.dll", "curand64_10.dll"];

fn resource_file() -> Vec<u8> {
    let mut res = Vec::new();
    // Every .res file starts with an empty entry.
    entry(&mut res, 0, 0, &[]);
    // The group lists the sizes: reserved, type 1 (icon), count, then one record each.
    let mut group = Vec::new();
    for value in [0, 1, SIZES.len() as u16] {
        group.extend(value.to_le_bytes());
    }
    for (id, size) in (1u16..).zip(SIZES) {
        let image = bitmap(size);
        entry(&mut res, RT_ICON, id, &image);
        // 256 is written as 0.
        let side = (size % 256) as u8;
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        group.extend((image.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, &group);
    res
}

/// One resource: a header with numeric type and name, then the data padded to 4 bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for value in [0xFFFF, kind, 0xFFFF, name] {
        res.extend(value.to_le_bytes());
    }
    // Data version, memory flags, language, version, characteristics.
    res.extend([0; 16]);
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}

/// An icon image: a 32-bit bitmap, rows bottom-up in BGRA, then an all-zero mask.
fn bitmap(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes());
    out.extend(size.to_le_bytes());
    // The height counts the picture and the mask.
    out.extend((size * 2).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    for row in pixels(size).chunks(size as usize * 4).rev() {
        for p in row.chunks(4) {
            out.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    out.resize(out.len() + (mask_row * size) as usize, 0);
    out
}

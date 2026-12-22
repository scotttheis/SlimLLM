//! Upscale: a finished picture at 2x, 4x, 6x or 8x. Real-ESRGAN (a 64 MB model, downloaded at
//! the first use) enlarges it four times; the other sizes are resampled from that. It runs
//! beside whatever is already in the graphics card and unloads nothing.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use candle_core::{DType, Device};
use candle_nn::VarBuilder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbImage};
use slimllm_core::download::{DownloadFile, STALL_LIMIT, download};

use crate::api::{BoxFut, Cancel, Phase, Picture, Progress, Size};
use crate::error::{ImageError, Result};
use crate::rrdb::{Net, SCALE, Shape};

/// The choices offered.
pub const FACTORS: [u32; 4] = [2, 4, 6, 8];
/// The largest upscaled picture, in pixels.
const MAX_PIXELS: u64 = 100_000_000;
const FILE: &str = "RealESRGAN_x4plus.pth";
const URL: &str =
    "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.1.0/RealESRGAN_x4plus.pth";
const BYTES: u64 = 67_040_989;
const SHA256: &str = "4fa0d38905f75ac06eb49a7951b426670021be3018265fd191d2125df9d682f1";
/// Tile sizes to try, each smaller one needing less graphics memory.
const TILES: [u32; 3] = [128, 96, 64];

pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

/// Makes the picture at `source` again at `target` size. Tests use [`FakeUpscaler`].
pub trait Upscaler: Send + Sync {
    fn upscale(
        &self,
        source: PathBuf,
        target: Size,
        cancel: Cancel,
        progress: OnProgress,
    ) -> BoxFut<'static, Result<Picture>>;
}

/// The size of a `from` picture upscaled `factor` times, if that is offered and not too big.
pub fn target_size(from: Size, factor: u32) -> Result<Size> {
    if !FACTORS.contains(&factor) {
        return Err(ImageError::BadRequest("Pick 2x, 4x, 6x or 8x.".into()));
    }
    let size = Size {
        width: from.width.saturating_mul(factor),
        height: from.height.saturating_mul(factor),
    };
    if u64::from(size.width) * u64::from(size.height) > MAX_PIXELS {
        return Err(ImageError::BadRequest(format!(
            "{factor}x would be {}x{}, which is too big. Pick a smaller size.",
            size.width, size.height
        )));
    }
    Ok(size)
}

fn encode(picture: RgbImage, target: Size, started: Instant) -> Result<Picture> {
    let picture = if picture.dimensions() == (target.width, target.height) {
        picture
    } else {
        image::imageops::resize(&picture, target.width, target.height, FilterType::Lanczos3)
    };
    let mut png = Vec::new();
    DynamicImage::ImageRgb8(picture)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|e| ImageError::Store(format!("could not write the upscaled picture: {e}")))?;
    Ok(Picture {
        png,
        size: target,
        seconds: started.elapsed().as_secs_f32(),
    })
}

fn read(source: &std::path::Path) -> Result<RgbImage> {
    let picture = image::open(source)
        .map_err(|_| ImageError::BadRequest("That picture could not be opened.".into()))?;
    Ok(picture.to_rgb8())
}

fn at(progress: &OnProgress, phase: Phase, percent: u64) {
    let percent = u8::try_from(percent.min(100)).unwrap_or(100);
    progress(Progress { phase, percent });
}

/// The real upscaler. `folder` holds the model file.
pub struct RealEsrgan {
    pub folder: PathBuf,
}

impl RealEsrgan {
    /// Downloads the model at the first use.
    async fn model(folder: PathBuf, cancel: &Cancel, progress: &OnProgress) -> Result<PathBuf> {
        let path = folder.join(FILE);
        if path.is_file() {
            return Ok(path);
        }
        let file = DownloadFile {
            path: FILE.into(),
            url: URL.into(),
            dest: path.clone(),
            bytes: BYTES,
            sha256: SHA256.into(),
        };
        let report = |p: slimllm_core::download::Progress| {
            at(progress, Phase::Reading, p.bytes_done * 100 / BYTES);
        };
        download(
            &[file],
            &reqwest::Client::new(),
            None,
            cancel,
            STALL_LIMIT,
            &report,
        )
        .await
        .map_err(|e| match cancel.is_cancelled() {
            true => ImageError::Cancelled,
            false => ImageError::Engine(format!("could not download the upscaling model: {e}")),
        })?;
        Ok(path)
    }
}

/// The work on the graphics card, on a blocking thread.
fn run(
    model: &std::path::Path,
    source: &std::path::Path,
    target: Size,
    cancel: &Cancel,
    progress: &OnProgress,
) -> Result<Picture> {
    let started = Instant::now();
    let failed = |e: candle_core::Error| ImageError::Engine(format!("upscaling: {e}"));
    let picture = read(source)?;
    #[cfg(target_os = "macos")]
    let device = Device::new_metal(0)
        .map_err(|e| ImageError::Engine(format!("could not open the Metal device: {e}")))?;
    #[cfg(not(target_os = "macos"))]
    let device = Device::new_cuda(0)
        .map_err(|e| ImageError::NeedsCuda(format!("a working graphics card: {e}")))?;
    let step = |done: u32, total: u32| {
        let phase = Phase::Drawing {
            step: done + 1,
            total,
        };
        at(
            progress,
            phase,
            u64::from(done) * 100 / u64::from(total.max(1)),
        );
        !cancel.is_cancelled()
    };
    for tile in TILES {
        let outcome = VarBuilder::from_pth_with_state(model, DType::F16, "params_ema", &device)
            .and_then(|vb| Net::new(Shape::X4PLUS, &vb))
            .and_then(|net| net.enlarge(&picture, tile, &step));
        match outcome {
            Ok(Some(big)) => {
                debug_assert_eq!(big.width(), picture.width() * SCALE);
                at(progress, Phase::Finishing, 100);
                return encode(big, target, started);
            }
            Ok(None) => return Err(ImageError::Cancelled),
            Err(error) if error.to_string().to_lowercase().contains("memory") => {
                tracing::warn!(%error, tile, "upscaling ran out of graphics memory");
            }
            Err(error) => return Err(failed(error)),
        }
    }
    Err(ImageError::GpuBusy(
        "Not enough free graphics memory to upscale. Press Unload or Release to free some, then \
         try again."
            .into(),
    ))
}

impl Upscaler for RealEsrgan {
    fn upscale(
        &self,
        source: PathBuf,
        target: Size,
        cancel: Cancel,
        progress: OnProgress,
    ) -> BoxFut<'static, Result<Picture>> {
        let folder = self.folder.clone();
        Box::pin(async move {
            let model = Self::model(folder, &cancel, &progress).await?;
            tokio::task::spawn_blocking(move || run(&model, &source, target, &cancel, &progress))
                .await
                .map_err(|e| ImageError::Engine(format!("upscaling stopped: {e}")))?
        })
    }
}

/// For tests: plain resampling, no model and no graphics card.
pub struct FakeUpscaler;

impl Upscaler for FakeUpscaler {
    fn upscale(
        &self,
        source: PathBuf,
        target: Size,
        _cancel: Cancel,
        _progress: OnProgress,
    ) -> BoxFut<'static, Result<Picture>> {
        Box::pin(async move { encode(read(&source)?, target, Instant::now()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_on_offer() {
        let from = Size {
            width: 1024,
            height: 768,
        };
        let to = target_size(from, 6).unwrap();
        assert_eq!((to.width, to.height), (6144, 4608));
        assert!(target_size(from, 3).is_err());
        let big = Size {
            width: 2048,
            height: 2048,
        };
        assert!(target_size(big, 8).is_err());
    }

    /// The whole path on the graphics card, with the variables below; `SLIMLLM_ESRGAN` names
    /// the model's folder's file.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs the downloaded model and an NVIDIA card"]
    async fn real_model_on_the_card() {
        let var = |name: &str| std::env::var(name).expect(name);
        let model = PathBuf::from(var("SLIMLLM_ESRGAN"));
        let source = PathBuf::from(var("SLIMLLM_ESRGAN_IN"));
        let (width, height) = read(&source).unwrap().dimensions();
        let target = target_size(Size { width, height }, 8).unwrap();
        let upscaler = RealEsrgan {
            folder: model.parent().unwrap().to_path_buf(),
        };
        let picture = upscaler
            .upscale(source, target, Cancel::new(), Arc::new(|_| {}))
            .await
            .unwrap();
        println!("{target:?} in {:.1} s", picture.seconds);
        std::fs::write(var("SLIMLLM_ESRGAN_OUT"), picture.png).unwrap();
    }

    /// The real model on a small picture, on the processor. Run by hand:
    /// `SLIMLLM_ESRGAN=<model> SLIMLLM_ESRGAN_IN=<png> SLIMLLM_ESRGAN_OUT=<png>`.
    #[test]
    #[ignore = "needs the downloaded model"]
    fn real_model_on_the_processor() {
        let var = |name: &str| std::env::var(name).expect(name);
        let vb = VarBuilder::from_pth_with_state(
            var("SLIMLLM_ESRGAN"),
            DType::F32,
            "params_ema",
            &Device::Cpu,
        )
        .unwrap();
        let net = Net::new(Shape::X4PLUS, &vb).unwrap();
        let picture = read(var("SLIMLLM_ESRGAN_IN").as_ref()).unwrap();
        let big = net.enlarge(&picture, 64, &|_, _| true).unwrap().unwrap();
        big.save(var("SLIMLLM_ESRGAN_OUT")).unwrap();
    }
}

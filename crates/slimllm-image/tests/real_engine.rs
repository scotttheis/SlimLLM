//! Real-engine parity tests (card 19.30). All `#[ignore]`. They need: the GPU free of other
//! work (a free graphics card), the model folder (`C:\Models\Image`), the
//! engine (`C:\SlimLLM-test\img\sdcpp\bin\sd-server.exe`) and the golden pictures
//! (`C:\SlimLLM-test\img\golden\sdcpp`). Override with `SLIMLLM_IMAGE_MODELS`, `SLIMLLM_SD_SERVER`,
//! `SLIMLLM_GOLDEN`.
mod common;
use common::psnr;
use common::real::{engine_setup, golden_dir, refs_of, row, size_of};
use slimllm_image::sd_engine::SdEngine;
use slimllm_image::{Cancel, ImageEngine, Plan, RefPicture, Request, Size, Strategy, Variant};

async fn run(file: &str, budget_mib: u32) -> (Vec<u8>, Vec<u8>) {
    let golden = golden_dir();
    let row = row(&golden, file);
    let refs = refs_of(&golden, &row);
    let made = generate(&row.prompt, refs, row.size, row.seed, budget_mib).await;
    (made, std::fs::read(golden.join(file)).expect("golden"))
}

async fn generate(
    prompt: &str,
    refs: Vec<RefPicture>,
    size: Size,
    seed: u32,
    budget_mib: u32,
) -> Vec<u8> {
    let data = tempfile::tempdir().expect("tempdir");
    let mut engine = SdEngine::fixed(engine_setup(data.path()));
    let plan = Plan {
        strategy: Strategy::Staged,
        budget_mib,
    };
    let request = Request {
        prompt: prompt.to_string(),
        refs,
        size,
        seed,
    };
    let made = async {
        engine.prepare(&plan, Variant::Normal).await?;
        engine.generate(&request, &Cancel::new(), &|_| {}).await
    }
    .await;
    engine.stop().await;
    made.expect("picture").png
}

fn flat_ref(w: u32, h: u32) -> RefPicture {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        w,
        h,
        image::Rgb([200, 120, 60]),
    ));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode");
    RefPicture {
        png,
        size: Size {
            width: w,
            height: h,
        },
    }
}

async fn check(file: &str, budget_mib: u32, min_db: f64) {
    let (made, golden) = run(file, budget_mib).await;
    let db = psnr(&made, &golden);
    println!("{file} budget {budget_mib}: PSNR {db:.2} dB");
    assert!(db >= min_db, "{file}: PSNR {db:.2} < {min_db}");
}

mod real_engine {
    use super::check;

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn new_picture_budget_10() {
        check("p1_composition.png", 10240, 60.0).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn new_picture_budget_6() {
        check("p3_text.png", 6144, 45.0).await;
    }

    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn edit_budget_6() {
        check("e2_text_s1.png", 6144, 35.0).await;
    }

    /// Reference pictures keep their shape (4000x256 and 96x416 reach the engine as they are).
    #[tokio::test]
    #[ignore = "needs the GPU, the model folder and sd-server"]
    async fn odd_shaped_references() {
        let out = super::Size {
            width: 1024,
            height: 1024,
        };
        for (w, h) in [(4000, 256), (96, 416)] {
            let png = super::generate(
                "Make the background blue",
                vec![super::flat_ref(w, h)],
                out,
                1,
                6144,
            )
            .await;
            assert_eq!(super::size_of(&png), out, "{w}x{h}");
        }
    }
}

//! The Real-ESRGAN x4 network (RRDBNet) and running it over a picture in tiles, so that a big
//! picture needs no more graphics memory than a small one.

use candle_core::{DType, Device, Result, Tensor};
use candle_nn::{Conv2d, Conv2dConfig, Module, VarBuilder, ops::leaky_relu};
use image::RgbImage;

/// What the network enlarges by.
pub(crate) const SCALE: u32 = 4;
/// Pixels of neighbouring picture each tile also sees, so that no seam shows.
const PAD: u32 = 10;

/// Channel counts and depth; [`Shape::X4PLUS`] is the released model.
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    pub(crate) features: usize,
    pub(crate) growth: usize,
    pub(crate) blocks: usize,
}

impl Shape {
    pub(crate) const X4PLUS: Shape = Shape {
        features: 64,
        growth: 32,
        blocks: 23,
    };
}

fn conv(input: usize, output: usize, vb: VarBuilder<'_>) -> Result<Conv2d> {
    let config = Conv2dConfig {
        padding: 1,
        ..Conv2dConfig::default()
    };
    candle_nn::conv2d(input, output, 3, config, vb)
}

fn lrelu(x: &Tensor) -> Result<Tensor> {
    leaky_relu(x, 0.2)
}

/// Five convolutions, each seeing everything before it.
struct Dense([Conv2d; 5]);

impl Dense {
    fn new(shape: Shape, vb: &VarBuilder<'_>) -> Result<Self> {
        let (f, g) = (shape.features, shape.growth);
        let one = |i: usize| {
            let output = if i == 5 { f } else { g };
            conv(f + (i - 1) * g, output, vb.pp(format!("conv{i}")))
        };
        Ok(Self([one(1)?, one(2)?, one(3)?, one(4)?, one(5)?]))
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let mut seen = x.clone();
        for layer in &self.0[..4] {
            let next = lrelu(&layer.forward(&seen)?)?;
            seen = Tensor::cat(&[&seen, &next], 1)?;
        }
        (self.0[4].forward(&seen)? * 0.2)? + x
    }
}

pub(crate) struct Net {
    first: Conv2d,
    body: Vec<[Dense; 3]>,
    body_end: Conv2d,
    up1: Conv2d,
    up2: Conv2d,
    hr: Conv2d,
    last: Conv2d,
    device: Device,
    dtype: DType,
}

impl Net {
    pub(crate) fn new(shape: Shape, vb: &VarBuilder<'_>) -> Result<Self> {
        let f = shape.features;
        let mut body = Vec::with_capacity(shape.blocks);
        for i in 0..shape.blocks {
            let block = vb.pp(format!("body.{i}"));
            body.push([
                Dense::new(shape, &block.pp("rdb1"))?,
                Dense::new(shape, &block.pp("rdb2"))?,
                Dense::new(shape, &block.pp("rdb3"))?,
            ]);
        }
        Ok(Self {
            first: conv(3, f, vb.pp("conv_first"))?,
            body,
            body_end: conv(f, f, vb.pp("conv_body"))?,
            up1: conv(f, f, vb.pp("conv_up1"))?,
            up2: conv(f, f, vb.pp("conv_up2"))?,
            hr: conv(f, f, vb.pp("conv_hr"))?,
            last: conv(f, 3, vb.pp("conv_last"))?,
            device: vb.device().clone(),
            dtype: vb.dtype(),
        })
    }

    /// `[1, 3, h, w]` in 0..1 to `[1, 3, 4h, 4w]`.
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let start = self.first.forward(x)?;
        let mut feat = start.clone();
        for block in &self.body {
            let mut out = feat.clone();
            for dense in block {
                out = dense.forward(&out)?;
            }
            feat = ((out * 0.2)? + feat)?;
        }
        let mut feat = (self.body_end.forward(&feat)? + start)?;
        for up in [&self.up1, &self.up2] {
            let (_, _, h, w) = feat.dims4()?;
            feat = lrelu(&up.forward(&feat.upsample_nearest2d(h * 2, w * 2)?)?)?;
        }
        self.last.forward(&lrelu(&self.hr.forward(&feat)?)?)
    }

    /// One tile of `picture`, enlarged.
    fn tile(&self, picture: &RgbImage, x: u32, y: u32, w: u32, h: u32) -> Result<RgbImage> {
        let cut = image::imageops::crop_imm(picture, x, y, w, h).to_image();
        let input = Tensor::from_vec(cut.into_raw(), (h as usize, w as usize, 3), &Device::Cpu)?
            .permute((2, 0, 1))?
            .unsqueeze(0)?
            .to_device(&self.device)?
            .to_dtype(self.dtype)?;
        let input = (input / 255.0)?;
        let output = (self.forward(&input)?.clamp(0.0, 1.0)? * 255.0)?;
        let pixels = output
            .round()?
            .squeeze(0)?
            .permute((1, 2, 0))?
            .flatten_all()?
            .to_dtype(DType::F32)?
            .to_dtype(DType::U8)?
            .to_vec1::<u8>()?;
        RgbImage::from_raw(w * SCALE, h * SCALE, pixels)
            .ok_or_else(|| candle_core::Error::Msg("the tile came out the wrong size".into()))
    }

    /// The whole picture four times as wide and tall, `tile` pixels at a time. `step` is told
    /// (done, total) before each tile; false stops the run and None is returned.
    pub(crate) fn enlarge(
        &self,
        picture: &RgbImage,
        tile: u32,
        step: &dyn Fn(u32, u32) -> bool,
    ) -> Result<Option<RgbImage>> {
        let (width, height) = picture.dimensions();
        let total = width.div_ceil(tile) * height.div_ceil(tile);
        let mut big = RgbImage::new(width * SCALE, height * SCALE);
        let mut done = 0;
        for y in (0..height).step_by(tile as usize) {
            for x in (0..width).step_by(tile as usize) {
                if !step(done, total) {
                    return Ok(None);
                }
                let (left, top) = (x.saturating_sub(PAD), y.saturating_sub(PAD));
                let right = (x + tile + PAD).min(width);
                let bottom = (y + tile + PAD).min(height);
                let out = self.tile(picture, left, top, right - left, bottom - top)?;
                let keep = image::imageops::crop_imm(
                    &out,
                    (x - left) * SCALE,
                    (y - top) * SCALE,
                    tile.min(width - x) * SCALE,
                    tile.min(height - y) * SCALE,
                );
                image::imageops::replace(
                    &mut big,
                    &*keep,
                    i64::from(x * SCALE),
                    i64::from(y * SCALE),
                );
                done += 1;
            }
        }
        Ok(Some(big))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With all weights zero the picture is black, at four times the size, however it is tiled.
    #[test]
    fn tiles_cover_the_whole_enlarged_picture() {
        let shape = Shape {
            features: 4,
            growth: 2,
            blocks: 1,
        };
        let vb = VarBuilder::zeros(DType::F32, &Device::Cpu);
        let net = Net::new(shape, &vb).unwrap();
        let picture = RgbImage::from_pixel(50, 34, image::Rgb([200, 100, 50]));
        let big = net.enlarge(&picture, 32, &|_, _| true).unwrap().unwrap();
        assert_eq!(big.dimensions(), (200, 136));
        assert!(big.pixels().all(|p| p.0 == [0, 0, 0]));
        assert!(net.enlarge(&picture, 32, &|_, _| false).unwrap().is_none());
    }
}

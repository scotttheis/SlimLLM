//! Materials and their pictures. Only the pictures a material uses are unpacked.

use std::io::Cursor;

use image::{ImageReader, Limits};
use serde::Deserialize as _;
use serde_json::Value;

use crate::access::Reader;
use crate::json::{self, Root};
use crate::model::{
    AlphaMode, Material, Motion, Outline, Shading, Texture, TextureRef, Toon, Wrap,
};
use crate::{Error, Result, materials_old};

const MAX_SIDE: u32 = 8192;

fn pair(value: &Value) -> Option<[f32; 2]> {
    Some([
        value.get(0)?.as_f64()? as f32,
        value.get(1)?.as_f64()? as f32,
    ])
}

fn texture_ref(info: &json::TextureInfo) -> TextureRef {
    let moved = &info.extensions["KHR_texture_transform"];
    TextureRef {
        texture: info.index,
        offset: pair(&moved["offset"]).unwrap_or([0.0; 2]),
        scale: pair(&moved["scale"]).unwrap_or([1.0; 2]),
    }
}

fn number(from: &Value, or: f32) -> f32 {
    let number = from.as_f64().map(|n| n as f32);
    number.filter(|n| n.is_finite()).unwrap_or(or)
}

fn color(from: &Value, or: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| number(&from[i], or))
}

/// A picture named by the MToon part of the file, and its own scale.
fn toon_texture(from: &Value) -> (Option<TextureRef>, f32) {
    let info = json::TextureInfo::deserialize(from).ok();
    let scale = info.as_ref().and_then(|info| info.scale).unwrap_or(1.0);
    (info.as_ref().map(texture_ref), scale)
}

/// The defaults are the ones in the MToon specification.
fn toon(from: &Value) -> Toon {
    let texture = |name: &str| toon_texture(&from[name]).0;
    let (shift_texture, shift_scale) = toon_texture(&from["shadingShiftTexture"]);
    let width = number(&from["outlineWidthFactor"], 0.0);
    let on_screen = match from["outlineWidthMode"].as_str() {
        Some("worldCoordinates") => Some(false),
        Some("screenCoordinates") => Some(true),
        _ => None,
    };
    let outline = on_screen.filter(|_| width > 0.0).map(|on_screen| Outline {
        width,
        on_screen,
        width_texture: texture("outlineWidthMultiplyTexture"),
        color: color(&from["outlineColorFactor"], 0.0),
        mix: number(&from["outlineLightingMixFactor"], 1.0).clamp(0.0, 1.0),
    });
    Toon {
        shade: color(&from["shadeColorFactor"], 0.0),
        shade_texture: texture("shadeMultiplyTexture"),
        shift: number(&from["shadingShiftFactor"], 0.0),
        shift_texture,
        shift_scale,
        toony: number(&from["shadingToonyFactor"], 0.9).clamp(0.0, 1.0),
        matcap: color(&from["matcapFactor"], 1.0),
        matcap_texture: texture("matcapTexture"),
        rim: color(&from["parametricRimColorFactor"], 0.0),
        rim_power: number(&from["parametricRimFresnelPowerFactor"], 5.0),
        rim_lift: number(&from["parametricRimLiftFactor"], 0.0),
        rim_mix: number(&from["rimLightingMixFactor"], 1.0).clamp(0.0, 1.0),
        rim_texture: texture("rimMultiplyTexture"),
        outline,
        motion: Motion {
            slide: [
                number(&from["uvAnimationScrollXSpeedFactor"], 0.0),
                number(&from["uvAnimationScrollYSpeedFactor"], 0.0),
            ],
            spin: number(&from["uvAnimationRotationSpeedFactor"], 0.0),
            mask: texture("uvAnimationMaskTexture"),
        },
    }
}

fn material(from: &json::Material) -> Material {
    let extensions = &from.extensions;
    let mtoon = &extensions["VRMC_materials_mtoon"];
    let strength = &extensions["KHR_materials_emissive_strength"]["emissiveStrength"];
    let strength = number(strength, 1.0);
    let alpha = match from.alpha_mode.as_deref() {
        Some("MASK") => AlphaMode::Mask(from.alpha_cutoff.unwrap_or(0.5)),
        Some("BLEND") => AlphaMode::Blend,
        _ => AlphaMode::Opaque,
    };
    let depth_write = mtoon["transparentWithZWrite"].as_bool().unwrap_or(false);
    let queue = mtoon["renderQueueOffsetNumber"].as_i64().unwrap_or(0);
    let shading = if !mtoon.is_null() {
        Shading::Toon(Box::new(toon(mtoon)))
    } else if extensions.get("KHR_materials_unlit").is_some() {
        Shading::Unlit
    } else {
        Shading::Soft
    };
    let base = &from.pbr_metallic_roughness;
    let detail = from.normal_texture.as_ref();
    Material {
        name: from.name.clone(),
        color: base.base_color_factor.unwrap_or([1.0; 4]),
        color_texture: base.base_color_texture.as_ref().map(texture_ref),
        glow: from.emissive_factor.map(|part| part * strength),
        glow_texture: from.emissive_texture.as_ref().map(texture_ref),
        alpha,
        double_sided: from.double_sided,
        depth_write: alpha != AlphaMode::Blend || depth_write,
        queue: i32::try_from(queue).unwrap_or(0),
        detail_texture: detail.map(texture_ref),
        detail: detail.and_then(|info| info.scale).unwrap_or(1.0),
        roughness: base.roughness_factor.unwrap_or(1.0).clamp(0.0, 1.0),
        shading,
    }
}

#[cfg(test)]
pub(crate) fn plain(from: &json::Material) -> Material {
    material(from)
}

pub fn read(root: &Root, reader: &Reader<'_>) -> Result<(Vec<Material>, Vec<Texture>)> {
    let old = &root.extensions["VRM"]["materialProperties"];
    let mut materials: Vec<Material> = root
        .materials
        .iter()
        .enumerate()
        .map(|(i, from)| match materials_old::upgrade(from, &old[i]) {
            Some(new) => material(&new),
            None => material(from),
        })
        .collect();
    // The pictures in use, each once. One used both ways is kept both ways.
    let mut wanted: Vec<(usize, bool)> = Vec::new();
    for (used, numbers) in materials.iter_mut().flat_map(Material::pictures) {
        let this = (used.texture, numbers);
        let place = wanted.iter().position(|have| *have == this);
        used.texture = place.unwrap_or_else(|| {
            wanted.push(this);
            wanted.len() - 1
        });
    }
    let mut packed = Vec::with_capacity(wanted.len());
    for (at, numbers) in wanted {
        let (data, sampler) = source(root, reader, at)?;
        packed.push((data, sampler, numbers));
    }
    // Unpacking is most of the loading time, so every picture gets a thread.
    let textures: Result<Vec<Texture>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = packed
            .into_iter()
            .map(|(data, sampler, numbers)| scope.spawn(move || unpack(data, sampler, numbers)))
            .collect();
        jobs.into_iter()
            .map(|job| {
                job.join()
                    .unwrap_or_else(|_| Err(Error::new("A picture in the file is broken.")))
            })
            .collect()
    });
    Ok((materials, textures?))
}

fn source<'a>(
    root: &'a Root,
    reader: &Reader<'a>,
    at: usize,
) -> Result<(&'a [u8], Option<&'a json::Sampler>)> {
    let missing = || Error::new("A picture is missing from the file.");
    let texture = root.textures.get(at).ok_or_else(missing)?;
    let image = texture.source.and_then(|i| root.images.get(i));
    let view = image.and_then(|image| image.buffer_view);
    let sampler = texture.sampler.and_then(|i| root.samplers.get(i));
    Ok((reader.view(view.ok_or_else(missing)?)?, sampler))
}

fn unpack(data: &[u8], sampler: Option<&json::Sampler>, numbers: bool) -> Result<Texture> {
    let broken = |error: &dyn std::fmt::Display| {
        Error::new(format!("A picture in the file cannot be read: {error}"))
    };
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|error| broken(&error))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let picture = reader
        .decode()
        .map_err(|error| broken(&error))?
        .into_rgba8();
    let wrap = |mode: Option<u32>| match mode {
        Some(33071) => Wrap::Clamp,
        Some(33648) => Wrap::Mirror,
        _ => Wrap::Repeat,
    };
    Ok(Texture {
        width: picture.width(),
        height: picture.height(),
        rgba: picture.into_raw(),
        repeat: [
            wrap(sampler.and_then(|s| s.wrap_s)),
            wrap(sampler.and_then(|s| s.wrap_t)),
        ],
        nearest: sampler.and_then(|s| s.mag_filter) == Some(9728),
        numbers,
    })
}

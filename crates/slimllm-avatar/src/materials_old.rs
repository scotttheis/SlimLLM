//! VRM 0.x keeps its anime shading in a list of its own, with other names and units. This
//! rewrites one entry as a VRM 1.0 material. The sums are the ones pixiv's three-vrm uses.

use serde_json::{Map, Value, json};

use crate::json;

/// The material as VRM 1.0 would have it; `None` when the file's own one is right already.
pub fn upgrade(from: &json::Material, old: &Value) -> Option<json::Material> {
    let shader = old["shader"].as_str()?;
    if shader == "VRM/MToon" {
        Some(mtoon(from, old))
    } else if shader.starts_with("VRM/Unlit") {
        Some(unlit(from, old, shader))
    } else {
        None
    }
}

fn float(old: &Value, name: &str, or: f64) -> f64 {
    old["floatProperties"][name].as_f64().unwrap_or(or)
}

/// Old colours are written as they look; the new ones are linear. Opacity is linear in both.
fn color(old: &Value, name: &str, or: [f64; 4]) -> [f64; 4] {
    let from = &old["vectorProperties"][name];
    let mut color = or;
    for (i, part) in color.iter_mut().enumerate() {
        *part = from[i].as_f64().unwrap_or(*part);
        if i < 3 {
            *part = part.max(0.0).powf(2.2);
        }
    }
    color
}

/// A picture, placed as the colour picture is: old files have one place for all.
fn picture(old: &Value, name: &str) -> Option<Value> {
    let index = old["textureProperties"][name].as_u64()?;
    let place = &old["vectorProperties"]["_MainTex"];
    let at = |i: usize, or: f64| place[i].as_f64().unwrap_or(or);
    let scale = [at(2, 1.0), at(3, 1.0)];
    // Old pictures are measured from the bottom.
    let offset = [at(0, 0.0), 1.0 - scale[1] - at(1, 0.0)];
    let moved = json!({ "offset": offset, "scale": scale });
    Some(json!({ "index": index, "extensions": { "KHR_texture_transform": moved } }))
}

fn info(old: &Value, name: &str) -> Option<json::TextureInfo> {
    serde_json::from_value(picture(old, name)?).ok()
}

fn rgb(color: [f64; 4]) -> [f32; 3] {
    [0, 1, 2].map(|i| color[i] as f32)
}

/// What both kinds have: colour, picture and how see-through it is.
fn base(from: &json::Material, old: &Value, alpha: &str) -> json::Material {
    let mut new = from.clone();
    let color = color(old, "_Color", [1.0; 4]);
    new.pbr_metallic_roughness = json::Pbr {
        base_color_factor: Some(color.map(|part| part as f32)),
        base_color_texture: info(old, "_MainTex"),
        roughness_factor: from.pbr_metallic_roughness.roughness_factor,
    };
    new.alpha_mode = Some(alpha.to_owned());
    new.alpha_cutoff = Some(float(old, "_Cutoff", 0.5) as f32);
    new
}

fn unlit(from: &json::Material, old: &Value, shader: &str) -> json::Material {
    let alpha = match shader {
        "VRM/UnlitTransparent" | "VRM/UnlitTransparentZWrite" => "BLEND",
        "VRM/UnlitCutout" => "MASK",
        _ => "OPAQUE",
    };
    let mut new = base(from, old, alpha);
    // Anime shading with one colour for light and shadow is unlit, and it keeps the order.
    let color = color(old, "_Color", [1.0; 4]);
    new.extensions = json!({ "VRMC_materials_mtoon": {
        "transparentWithZWrite": shader == "VRM/UnlitTransparentZWrite",
        "renderQueueOffsetNumber": old["renderQueue"],
        "shadeColorFactor": color[..3],
        "shadeMultiplyTexture": picture(old, "_MainTex"),
    } });
    new
}

fn mtoon(from: &json::Material, old: &Value) -> json::Material {
    let has = |word: &str| old["keywordMap"][word].as_bool() == Some(true);
    let (blend, cut) = (has("_ALPHABLEND_ON"), has("_ALPHATEST_ON"));
    let alpha = if blend {
        "BLEND"
    } else if cut {
        "MASK"
    } else {
        "OPAQUE"
    };
    let mut new = base(from, old, alpha);
    new.double_sided = float(old, "_CullMode", 2.0) == 0.0;
    new.normal_texture = info(old, "_BumpMap");
    if let Some(normal) = &mut new.normal_texture {
        normal.scale = Some(float(old, "_BumpScale", 1.0) as f32);
    }
    new.emissive_factor = rgb(color(old, "_EmissionColor", [0.0; 4]));
    new.emissive_texture = info(old, "_EmissionMap");

    // The edge of the shadow was measured from its other side.
    let old_shift = float(old, "_ShadeShift", 0.0);
    let old_toony = float(old, "_ShadeToony", 0.9);
    let toony = old_toony + (1.0 - old_toony) * (0.5 + 0.5 * old_shift);
    let shift = -old_shift - (1.0 - toony);
    let outline_mode = match float(old, "_OutlineWidthMode", 0.0) as i32 {
        1 => "worldCoordinates",
        2 => "screenCoordinates",
        _ => "none",
    };
    let outline_mix = if float(old, "_OutlineColorMode", 0.0) == 1.0 {
        float(old, "_OutlineLightingMix", 1.0)
    } else {
        0.0
    };
    let mut toon = Map::new();
    let mut set = |name: &str, value: Value| toon.insert(name.to_owned(), value);
    set(
        "transparentWithZWrite",
        json!(blend && float(old, "_ZWrite", 0.0) == 1.0),
    );
    set("renderQueueOffsetNumber", old["renderQueue"].clone());
    for (name, from, or) in [
        ("shadeColorFactor", "_ShadeColor", [0.97, 0.81, 0.86, 1.0]),
        ("parametricRimColorFactor", "_RimColor", [0.0; 4]),
        ("outlineColorFactor", "_OutlineColor", [0.0; 4]),
    ] {
        set(name, json!(color(old, from, or)[..3]));
    }
    for (name, value) in [
        ("shadingShiftFactor", shift),
        ("shadingToonyFactor", toony),
        (
            "parametricRimFresnelPowerFactor",
            float(old, "_RimFresnelPower", 1.0),
        ),
        ("parametricRimLiftFactor", float(old, "_RimLift", 0.0)),
        ("rimLightingMixFactor", float(old, "_RimLightingMix", 0.0)),
        // Centimetres.
        (
            "outlineWidthFactor",
            0.01 * float(old, "_OutlineWidth", 0.0),
        ),
        ("outlineLightingMixFactor", outline_mix),
        (
            "uvAnimationScrollXSpeedFactor",
            float(old, "_UvAnimScrollX", 0.0),
        ),
        (
            "uvAnimationScrollYSpeedFactor",
            -float(old, "_UvAnimScrollY", 0.0),
        ),
        (
            "uvAnimationRotationSpeedFactor",
            float(old, "_UvAnimRotation", 0.0),
        ),
    ] {
        set(name, json!(value));
    }
    set("outlineWidthMode", json!(outline_mode));
    for (name, from) in [
        ("shadeMultiplyTexture", "_ShadeTexture"),
        ("rimMultiplyTexture", "_RimTexture"),
        ("outlineWidthMultiplyTexture", "_OutlineWidthTexture"),
        ("uvAnimationMaskTexture", "_UvAnimMaskTexture"),
    ] {
        set(name, json!(picture(old, from)));
    }
    let matcap = old["textureProperties"]["_SphereAdd"].as_u64();
    set(
        "matcapTexture",
        json!(matcap.map(|i| json!({ "index": i }))),
    );
    new.extensions = json!({ "VRMC_materials_mtoon": toon });
    new
}

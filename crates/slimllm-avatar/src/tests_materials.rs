//! Anime shading: read from VRM 1.0, and translated from VRM 0.x.

use image::{ImageFormat, RgbaImage};
use serde_json::{Value, json};

use crate::json;
use crate::materials_old::upgrade;
use crate::model::{AlphaMode, Model, Shading};
use crate::tests::{figure, figure_with, glb};

/// The small figure with this one material, and pictures 0 and 1 to use in it.
fn with_material(material: &Value, extensions: Option<Value>) -> Model {
    let (mut root, mut bin) = figure();
    let mut png = std::io::Cursor::new(Vec::new());
    let picture = RgbaImage::from_pixel(1, 1, image::Rgba([9, 8, 7, 255]));
    picture.write_to(&mut png, ImageFormat::Png).expect("png");
    let png = png.into_inner();
    let view = json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": png.len() });
    bin.extend(png);
    root["bufferViews"]
        .as_array_mut()
        .expect("a list")
        .push(view);
    root["images"] = json!([{ "bufferView": 4 }]);
    root["textures"] = json!([{ "source": 0 }, { "source": 0 }]);
    root["materials"] = json!([material]);
    if let Some(extensions) = extensions {
        root["extensions"] = extensions;
    }
    crate::from_bytes(&glb(&root, &bin)).expect("loads")
}

#[test]
fn anime_shading_is_read_with_the_values_the_file_leaves_out() {
    let model = with_material(
        &json!({
            "extensions": { "KHR_materials_unlit": {}, "VRMC_materials_mtoon": {
                "shadeColorFactor": [0.5, 0.25, 0.125],
                "outlineWidthMode": "screenCoordinates", "outlineWidthFactor": 0.01,
                "uvAnimationScrollYSpeedFactor": 0.5 } } }),
        None,
    );
    let toon = model.materials[0].toon().expect("anime wins over unlit");
    assert_eq!(toon.shade, [0.5, 0.25, 0.125]);
    assert_eq!((toon.toony, toon.rim_power, toon.rim_mix), (0.9, 5.0, 1.0));
    assert_eq!(toon.motion.slide, [0.0, 0.5]);
    assert!(model.moves());
    let outline = toon.outline.expect("an outline");
    assert!(outline.on_screen);
    assert_eq!((outline.width, outline.mix), (0.01, 1.0));
}

#[test]
fn a_material_without_anime_shading_stays_as_it_was() {
    let shading = |extensions: Value| {
        let model = with_material(&json!({ "extensions": extensions }), None);
        assert!(!model.moves());
        model.materials[0].shading.clone()
    };
    assert_eq!(shading(json!({})), Shading::Soft);
    let unlit = json!({ "KHR_materials_unlit": {} });
    assert_eq!(shading(unlit), Shading::Unlit);
    // An outline needs a way of measuring and a width.
    for outline in [
        json!({ "outlineWidthFactor": 0.5, "outlineWidthMode": "none" }),
        json!({ "outlineWidthMode": "worldCoordinates" }),
    ] {
        let Shading::Toon(toon) = shading(json!({ "VRMC_materials_mtoon": outline })) else {
            panic!("anime shading");
        };
        assert_eq!(toon.outline, None);
    }
}

#[test]
fn a_picture_used_for_colour_and_for_numbers_is_kept_both_ways() {
    let model = with_material(
        &json!({
            "pbrMetallicRoughness": { "baseColorTexture": { "index": 1 } },
            "normalTexture": { "index": 1, "scale": 0.5 },
            "extensions": { "VRMC_materials_mtoon": {
                "shadeMultiplyTexture": { "index": 1 },
                "shadingShiftTexture": { "index": 1, "scale": 0.25 } } } }),
        None,
    );
    let material = &model.materials[0];
    let toon = material.toon().expect("anime");
    let color = material.color_texture.expect("a colour picture").texture;
    let detail = material.detail_texture.expect("a normal map").texture;
    assert_eq!(toon.shade_texture.map(|t| t.texture), Some(color));
    assert_eq!(toon.shift_texture.map(|t| t.texture), Some(detail));
    assert_eq!((material.detail, toon.shift_scale), (0.5, 0.25));
    assert_eq!(model.textures.len(), 2);
    assert!(!model.textures[color].numbers);
    assert!(model.textures[detail].numbers);
}

#[test]
fn a_missing_picture_is_a_message() {
    let broken = figure_with(|root| {
        root["materials"][0]["extensions"] = json!({ "VRMC_materials_mtoon": {
            "matcapTexture": { "index": 7 } } });
    });
    let error = broken.expect_err("must be refused").to_string();
    assert!(error.contains("picture is missing"), "{error}");
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-5, "{a} is not {b}");
}

#[test]
fn old_anime_shading_becomes_the_new_kind() {
    let old = json!({
        "shader": "VRM/MToon", "renderQueue": 3002,
        "floatProperties": { "_ShadeShift": -0.8, "_ShadeToony": 0.9, "_CullMode": 0,
            "_ZWrite": 1, "_OutlineWidth": 0.08, "_OutlineWidthMode": 1,
            "_OutlineColorMode": 0, "_OutlineLightingMix": 1, "_UvAnimScrollY": 2 },
        "keywordMap": { "_ALPHABLEND_ON": true },
        "textureProperties": { "_MainTex": 1, "_ShadeTexture": 1, "_SphereAdd": 0 },
        "vectorProperties": { "_Color": [0.5, 1, 1, 0.5], "_ShadeColor": [0.5, 0, 1, 1],
            "_MainTex": [0.25, 0.1, 0.5, 0.5] } });
    let extensions = json!({ "VRM": {
        "humanoid": { "humanBones": [
            { "bone": "hips", "node": 0 }, { "bone": "head", "node": 1 } ] },
        "materialProperties": [old] } });
    let model = with_material(&json!({}), Some(extensions));
    let material = &model.materials[0];
    let half = 0.5_f32.powf(2.2);
    near(material.color[0], half);
    near(material.color[3], 0.5);
    assert_eq!(material.alpha, AlphaMode::Blend);
    assert!(material.double_sided && material.depth_write);
    assert_eq!(material.queue, 3002);
    let place = material.color_texture.expect("a picture");
    assert_eq!(place.scale, [0.5, 0.5]);
    near(place.offset[0], 0.25);
    near(place.offset[1], 0.4);

    let toon = material.toon().expect("anime");
    near(toon.toony, 0.91);
    near(toon.shift, 0.71);
    near(toon.shade[0], half);
    assert!(toon.matcap_texture.is_some());
    let outline = toon.outline.expect("an outline");
    near(outline.width, 0.0008);
    assert!(!outline.on_screen);
    assert_eq!(outline.mix, 0.0, "a fixed colour");
    assert_eq!(toon.motion.slide, [0.0, -2.0], "up is the other way");
}

#[test]
fn other_old_materials_keep_their_own_colours() {
    let from = json::Material::default();
    let standard = json!({ "shader": "VRM_USE_GLTFSHADER" });
    assert!(upgrade(&from, &standard).is_none());
    assert!(upgrade(&from, &Value::Null).is_none());
    let cut = json!({ "shader": "VRM/UnlitCutout", "renderQueue": 2450,
        "floatProperties": { "_Cutoff": 0.25 } });
    let new = upgrade(&from, &cut).expect("translated");
    assert_eq!(new.alpha_mode.as_deref(), Some("MASK"));
    assert_eq!(new.alpha_cutoff, Some(0.25));
    let toon = &new.extensions["VRMC_materials_mtoon"];
    assert_eq!(toon["shadeColorFactor"], json!([1.0, 1.0, 1.0]));
}

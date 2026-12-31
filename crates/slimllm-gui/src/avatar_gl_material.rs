//! Hands one material to the GPU. The module rule of `avatar_gl` holds here too: the OpenGL
//! context must be current.

use eframe::glow::{self, HasContext as _};
use slimllm_avatar::{AlphaMode, Material, Motion, Outline, Shading, TextureRef, Toon};

use crate::avatar_gl_program::Program;

/// The pictures of the body program: name, and where it lies on the surface. The bones have
/// unit 0, so these start at 1.
const PICTURES: [(&str, &str); 9] = [
    ("color_picture", "color_move"),
    ("glow_picture", "glow_move"),
    ("detail_picture", "detail_move"),
    ("shade_picture", "shade_move"),
    ("shift_picture", "shift_move"),
    ("matcap_picture", "matcap_move"),
    ("rim_picture", "rim_move"),
    ("outline_picture", "outline_move"),
    ("motion_mask", "motion_mask_move"),
];

/// The pictures on the GPU, and a white one for materials without.
#[derive(Clone, Copy)]
pub struct Pictures<'a> {
    pub all: &'a [glow::Texture],
    /// Their numbers go on after `all`.
    pub extra: &'a [glow::Texture],
    pub white: glow::Texture,
}

impl Pictures<'_> {
    fn get(&self, at: usize) -> Option<&glow::Texture> {
        let own = self.all.get(at);
        own.or_else(|| self.extra.get(at.checked_sub(self.all.len())?))
    }
}

pub unsafe fn name_units(gl: &glow::Context, program: &Program) {
    unsafe {
        program.whole(gl, "bones", 0);
        for (unit, (name, _)) in (1..).zip(PICTURES) {
            program.whole(gl, name, unit);
        }
    }
}

pub unsafe fn release_units(gl: &glow::Context) {
    unsafe {
        for unit in (0..=PICTURES.len() as u32).rev() {
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        gl.disable(glow::SAMPLE_ALPHA_TO_COVERAGE);
        gl.disable(glow::SAMPLE_ALPHA_TO_ONE);
    }
}

unsafe fn switch(gl: &glow::Context, feature: u32, on: bool) {
    unsafe {
        if on {
            gl.enable(feature);
        } else {
            gl.disable(feature);
        }
    }
}

/// Sets the material for its surface. `time` is in seconds, for pictures that move.
pub unsafe fn surface(
    gl: &glow::Context,
    program: &Program,
    pictures: Pictures<'_>,
    material: Option<&Material>,
    time: f32,
) {
    let toon = material.and_then(Material::toon);
    let outline = toon.and_then(|t| t.outline.as_ref());
    let used: [Option<TextureRef>; PICTURES.len()] = [
        material.and_then(|m| m.color_texture),
        material.and_then(|m| m.glow_texture),
        material.and_then(|m| m.detail_texture),
        toon.and_then(|t| t.shade_texture),
        toon.and_then(|t| t.shift_texture),
        toon.and_then(|t| t.matcap_texture),
        toon.and_then(|t| t.rim_texture),
        outline.and_then(|o| o.width_texture),
        toon.and_then(|t| t.motion.mask),
    ];
    let alpha = material.map_or(AlphaMode::Opaque, |m| m.alpha);
    let (solid, cutoff) = match alpha {
        AlphaMode::Blend => (0, 0.0),
        AlphaMode::Opaque => (1, 0.0),
        AlphaMode::Mask(cutoff) => (2, cutoff),
    };
    let kind = match material.map(|m| &m.shading) {
        None | Some(Shading::Soft) => 0,
        Some(Shading::Unlit) => 1,
        Some(Shading::Toon(_)) => 2,
    };
    let detail = material.filter(|m| m.detail_texture.is_some());
    let motion = toon.map_or(Motion::default(), |t| t.motion);
    let motion = [motion.slide[0], motion.slide[1], motion.spin].map(|speed| speed * time);
    unsafe {
        for ((unit, (_, place)), used) in (1..).zip(PICTURES).zip(used) {
            let texture = used.and_then(|t| pictures.get(t.texture));
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, Some(*texture.unwrap_or(&pictures.white)));
            let at = used.map_or([0.0, 0.0, 1.0, 1.0], |t| {
                [t.offset[0], t.offset[1], t.scale[0], t.scale[1]]
            });
            program.four(gl, place, at);
        }
        switch(gl, glow::BLEND, alpha == AlphaMode::Blend);
        // Cut edges are smoothed by covering only some of a pixel's samples.
        let cut = matches!(alpha, AlphaMode::Mask(_));
        switch(gl, glow::SAMPLE_ALPHA_TO_COVERAGE, cut);
        switch(gl, glow::SAMPLE_ALPHA_TO_ONE, cut);
        let one_sided = !material.is_none_or(|m| m.double_sided);
        switch(gl, glow::CULL_FACE, one_sided);
        gl.cull_face(glow::BACK);
        gl.depth_mask(material.is_none_or(|m| m.depth_write));

        let color = material.map_or([0.8, 0.8, 0.8, 1.0], |m| m.color);
        program.four(gl, "color", color);
        program.three(gl, "glow", material.map_or([0.0; 3], |m| m.glow));
        program.number(gl, "detail", detail.map_or(0.0, |m| m.detail));
        program.number(gl, "roughness", material.map_or(0.6, |m| m.roughness));
        program.whole(gl, "kind", kind);
        program.whole(gl, "solid", solid);
        program.number(gl, "cutoff", cutoff);
        program.three(gl, "motion", motion);
        program.number(gl, "outline", 0.0);
        if let Some(toon) = toon {
            anime(gl, program, toon);
        }
    }
}

unsafe fn anime(gl: &glow::Context, program: &Program, toon: &Toon) {
    let shift_scale = toon.shift_texture.map_or(0.0, |_| toon.shift_scale);
    let matcap = toon.matcap_texture.map_or([0.0; 3], |_| toon.matcap);
    unsafe {
        program.three(gl, "shade", toon.shade);
        program.three(gl, "shift", [toon.shift, shift_scale, toon.toony]);
        program.three(gl, "matcap", matcap);
        program.three(gl, "rim", toon.rim);
        let shape = [toon.rim_power, toon.rim_lift, toon.rim_mix];
        program.three(gl, "rim_shape", shape);
    }
}

/// After [`surface`]: the same points again, for the outline.
pub unsafe fn outline(gl: &glow::Context, program: &Program, outline: &Outline) {
    let [r, g, b] = outline.color;
    unsafe {
        gl.enable(glow::CULL_FACE);
        gl.cull_face(glow::FRONT);
        program.number(gl, "outline", outline.width);
        program.whole(gl, "outline_on_screen", i32::from(outline.on_screen));
        program.four(gl, "outline_color", [r, g, b, outline.mix]);
    }
}

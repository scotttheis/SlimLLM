//! The background picture on the graphics card. The module rule of `avatar_gl` holds here
//! too: the OpenGL context must be current.

use eframe::glow::{self, HasContext as _};

use crate::avatar_gl_program::Program;
use crate::background_show::{Behind, Layer, Picture};

/// The pictures that are on the card: the one shown and the one it fades from.
#[derive(Default)]
pub(crate) struct Textures {
    held: Vec<(u64, glow::Texture)>,
}

impl Textures {
    /// Tells the program what is behind, for a stage `shape` times as wide as high.
    pub(crate) unsafe fn set(
        &mut self,
        gl: &glow::Context,
        program: &Program,
        behind: Option<&Behind>,
        shape: f32,
    ) -> Result<(), String> {
        let layers: Vec<&Layer> = behind
            .iter()
            .flat_map(|b| {
                let under = b.before.as_ref().map(|(layer, _)| layer);
                under.into_iter().chain([&b.now])
            })
            .collect();
        let kept = |serial| layers.iter().any(|l| l.picture.serial == serial);
        unsafe {
            self.held.retain(|(serial, texture)| {
                let keep = kept(*serial);
                if !keep {
                    gl.delete_texture(*texture);
                }
                keep
            });
            for (unit, (layer, name)) in layers.iter().zip(["first", "second"]).enumerate() {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                self.bind(gl, &layer.picture)?;
                program.whole(gl, name, unit as i32);
                program.four(gl, &format!("{name}_box"), window(layer, shape));
            }
            gl.active_texture(glow::TEXTURE0);
        }
        program_counts(gl, program, layers.len(), behind);
        Ok(())
    }

    unsafe fn bind(&mut self, gl: &glow::Context, picture: &Picture) -> Result<(), String> {
        unsafe {
            if let Some((_, texture)) = self.held.iter().find(|(s, _)| *s == picture.serial) {
                gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
                return Ok(());
            }
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            let [width, height] = picture.size.map(|side| side as i32);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&picture.rgba)),
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            self.held.push((picture.serial, texture));
        }
        Ok(())
    }

    pub(crate) unsafe fn clear(&mut self, gl: &glow::Context) {
        for (_, texture) in self.held.drain(..) {
            unsafe { gl.delete_texture(texture) };
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

fn program_counts(gl: &glow::Context, program: &Program, count: usize, behind: Option<&Behind>) {
    let mix = behind.and_then(|b| b.before.as_ref()).map_or(1.0, |b| b.1);
    // SAFETY: as in `set`.
    unsafe {
        program.whole(gl, "pictures", count as i32);
        program.number(gl, "came", mix);
    }
}

/// The part of the picture that covers the stage: how much of it (across, down) and how far
/// from its middle.
pub(crate) fn window(layer: &Layer, shape: f32) -> [f32; 4] {
    let [width, height] = layer.picture.size.map(|side| side.max(1) as f32);
    let own = width / height;
    let cover = if own > shape {
        [shape / own, 1.0]
    } else {
        [1.0, own / shape]
    };
    let [across, down] = cover.map(|part| part / layer.zoom);
    [across, down, layer.shift[0], layer.shift[1]]
}

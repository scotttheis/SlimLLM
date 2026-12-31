//! What the lamp sees of the character, as depths: a place farther from the lamp than what is
//! written there lies in shadow. The module rule of `avatar_gl` holds here too.

use eframe::glow::{self, HasContext as _};

const SIDE: i32 = 2048;
/// The texture unit it is read from; lower ones hold the bones and the material's pictures.
pub(crate) const UNIT: u32 = 10;

pub(crate) struct Shadow {
    pub(crate) frame: glow::Framebuffer,
    pub(crate) depth: glow::Texture,
}

impl Shadow {
    pub(crate) const SIDE: i32 = SIDE;

    pub(crate) unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let made = Self {
                frame: gl.create_framebuffer()?,
                depth: gl.create_texture()?,
            };
            gl.active_texture(glow::TEXTURE0 + UNIT);
            gl.bind_texture(glow::TEXTURE_2D, Some(made.depth));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                SIDE,
                SIDE,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                glow::PixelUnpackData::Slice(None),
            );
            for (what, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(made.frame));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(made.depth),
                0,
            );
            gl.draw_buffer(glow::NONE);
            gl.read_buffer(glow::NONE);
            let state = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            if state == glow::FRAMEBUFFER_COMPLETE {
                Ok(made)
            } else {
                made.delete(gl);
                Err("The graphics card refused the picture for the shadows.".into())
            }
        }
    }

    pub(crate) unsafe fn delete(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.frame);
            gl.delete_texture(self.depth);
        }
    }
}

//! Draws the character. The window has no depth buffer, so the character is drawn into a
//! picture of its own, and that picture is put in the window.
//!
//! Everything here needs the window's OpenGL context to be current: call it from a paint
//! callback or from the app's own frame.

use std::collections::BTreeSet;
use std::sync::Arc;

use eframe::glow::{self, HasContext as _};
use slimllm_avatar::glam::Mat4;
use slimllm_avatar::{Material, Model, Pose, Reds, Texture};

use crate::avatar_camera::View;
use crate::avatar_gl_back::Textures;
use crate::avatar_gl_model::GpuModel;
use crate::avatar_gl_program::Program;
use crate::avatar_gl_shadow::{self, Shadow};
use crate::avatar_lighting::Lighting;
use crate::avatar_shader as shader;
use crate::background_show::Behind;

/// Samples for each pixel, and how many pixels there may be for the first (thin lines need
/// it most in a small picture; in a big one it would take too much of the card's memory).
const SMOOTHING: [i32; 2] = [8, 4];
const SMALL: i32 = 1_500_000;
/// Neither side of the picture is bigger than this many pixels.
const MAX_SIDE: i32 = 4096;

/// One moment of the character, ready to draw.
#[derive(Clone)]
pub struct Frame {
    pub model: Arc<Model>,
    pub pose: Arc<Pose>,
    /// For each part, how strong each of its face shapes is.
    pub weights: Arc<Vec<Vec<f32>>>,
    /// Materials the face changes, as they look now.
    pub paints: Arc<Vec<(usize, Material)>>,
    /// How red the cheeks and the face are, and which points redden.
    pub red: [f32; 2],
    pub reds: Arc<Reds>,
    /// Parts that are not drawn.
    pub hidden: Arc<BTreeSet<usize>>,
    /// Pictures from outside the file; their numbers go on after the model's own.
    pub extra: Arc<Vec<Arc<Texture>>>,
    /// The light's colour, linear.
    pub light: [f32; 3],
    pub lighting: Lighting,
    /// What the lamp sees, for shadows.
    pub shadow: Mat4,
    pub view: View,
    pub backdrop: Backdrop,
    /// The background picture, over the backdrop's colours.
    pub behind: Option<Behind>,
    /// Seconds, for pictures that move by themselves; 0 when none do.
    pub time: f32,
}

/// The colours behind the character, as sRGB from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop {
    /// The same as the window around it.
    pub edge: [f32; 3],
    pub middle: [f32; 3],
}

impl Frame {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.model, &other.model)
            && Arc::ptr_eq(&self.pose, &other.pose)
            && Arc::ptr_eq(&self.weights, &other.weights)
            && Arc::ptr_eq(&self.paints, &other.paints)
            && Arc::ptr_eq(&self.hidden, &other.hidden)
            && Arc::ptr_eq(&self.extra, &other.extra)
            && self.lighting == other.lighting
            && self.shadow == other.shadow
            && self.red == other.red
            && self.light == other.light
            && self.view == other.view
            && self.backdrop == other.backdrop
            && self.behind == other.behind
            && self.time == other.time
    }
}

/// What the character has on the GPU.
#[derive(Default)]
pub struct Scene {
    programs: Option<Programs>,
    model: Option<GpuModel>,
    target: Option<Target>,
    lamp: Option<Shadow>,
    drawn: Option<Frame>,
    pictures: Textures,
}

struct Programs {
    body: Program,
    back: Program,
    show: Program,
    /// Core OpenGL draws nothing without one, even with no points in it.
    empty: glow::VertexArray,
}

/// The picture the character is drawn in.
struct Target {
    size: [i32; 2],
    smooth: glow::Framebuffer,
    smooth_buffers: [glow::Renderbuffer; 2],
    plain: glow::Framebuffer,
    picture: glow::Texture,
}

impl Scene {
    /// Draws the character over the part of the window that is the current viewport.
    /// `window` is the framebuffer the window is drawn in.
    pub fn paint(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        size: [i32; 2],
        window: Option<glow::Framebuffer>,
    ) -> Result<(), String> {
        let mut viewport = [0; 4];
        // SAFETY: the context is current (module rule); every object used is our own.
        unsafe {
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let drawn = self.draw(gl, frame, size);
            gl.bind_framebuffer(glow::FRAMEBUFFER, window);
            let [x, y, width, height] = viewport;
            gl.viewport(x, y, width, height);
            gl.enable(glow::SCISSOR_TEST);
            drawn?;
            if let (Some(programs), Some(target)) = (&self.programs, &self.target) {
                programs.show.use_it(gl);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(target.picture));
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
                gl.bind_vertex_array(Some(programs.empty));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.bind_vertex_array(None);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
        }
        Ok(())
    }

    /// The character on its backdrop as pixels: RGBA, solid, top row first.
    pub fn picture(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        size: [i32; 2],
    ) -> Result<Vec<u8>, String> {
        let row = size[0].max(1) as usize * 4;
        let mut pixels = vec![0; row * size[1].max(1) as usize];
        // SAFETY: as in `paint`; `pixels` holds exactly the area that is read.
        unsafe {
            let drawn = self.draw(gl, frame, size);
            if let (Ok(()), Some(target)) = (&drawn, &self.target) {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.plain));
                gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
                let into = glow::PixelPackData::Slice(Some(&mut pixels));
                let [width, height] = target.size;
                gl.read_pixels(0, 0, width, height, glow::RGBA, glow::UNSIGNED_BYTE, into);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            drawn?;
        }
        Ok(pixels.chunks_exact(row).rev().flatten().copied().collect())
    }

    /// Gives the character's memory on the GPU back.
    pub fn clear(&mut self, gl: &glow::Context) {
        if let Some(model) = self.model.take() {
            model.delete(gl);
        }
        if let Some(target) = self.target.take() {
            // SAFETY: as in `paint`; the target is not used again.
            unsafe { target.delete(gl) };
        }
        // SAFETY: as in `paint`.
        unsafe { self.pictures.clear(gl) };
        if let Some(lamp) = self.lamp.take() {
            // SAFETY: as in `paint`; it is not used again.
            unsafe { lamp.delete(gl) };
        }
        self.drawn = None;
    }

    pub fn is_empty(&self) -> bool {
        self.model.is_none()
            && self.target.is_none()
            && self.lamp.is_none()
            && self.pictures.is_empty()
    }

    /// Draws into our own picture, unless it already shows exactly this.
    unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        size: [i32; 2],
    ) -> Result<(), String> {
        let size = size.map(|side| side.clamp(1, MAX_SIDE));
        let fits = self.target.as_ref().is_some_and(|t| t.size == size);
        if fits && self.drawn.as_ref().is_some_and(|old| old.same(frame)) {
            return Ok(());
        }
        self.drawn = None;
        unsafe {
            if !fits {
                if let Some(old) = self.target.take() {
                    old.delete(gl);
                }
                self.target = Some(Target::new(gl, size)?);
            }
            if self.programs.is_none() {
                self.programs = Some(Programs::new(gl)?);
            }
            if !self.model.as_ref().is_some_and(|m| m.holds(&frame.model)) {
                if let Some(old) = self.model.take() {
                    old.delete(gl);
                }
                self.model = Some(GpuModel::new(gl, &frame.model, &frame.reds)?);
            }
            if frame.lighting.lamp().is_some() && self.lamp.is_none() {
                self.lamp = Some(Shadow::new(gl)?);
            }
            let (Some(target), Some(programs), Some(model)) =
                (&self.target, &self.programs, &mut self.model)
            else {
                return Ok(());
            };
            let lamp = self
                .lamp
                .as_ref()
                .filter(|_| frame.lighting.lamp().is_some());
            if let Some(lamp) = lamp {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(lamp.frame));
                gl.disable(glow::SCISSOR_TEST);
                gl.viewport(0, 0, Shadow::SIDE, Shadow::SIDE);
                gl.depth_mask(true);
                gl.clear_depth_f32(1.0);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                gl.disable(glow::BLEND);
                gl.enable(glow::DEPTH_TEST);
                gl.depth_func(glow::LEQUAL);
                model.draw(gl, &programs.body, frame, size[1], Some(&frame.shadow))?;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target.smooth));
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, size[0], size[1]);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            programs.back.use_it(gl);
            programs.back.three(gl, "edge", frame.backdrop.edge);
            programs.back.three(gl, "middle", frame.backdrop.middle);
            let shape = size[0] as f32 / size[1] as f32;
            self.pictures
                .set(gl, &programs.back, frame.behind.as_ref(), shape)?;
            gl.bind_vertex_array(Some(programs.empty));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            if let Some(lamp) = lamp {
                gl.active_texture(glow::TEXTURE0 + avatar_gl_shadow::UNIT);
                gl.bind_texture(glow::TEXTURE_2D, Some(lamp.depth));
                gl.active_texture(glow::TEXTURE0);
            }
            model.draw(gl, &programs.body, frame, size[1], None)?;
            gl.active_texture(glow::TEXTURE0 + avatar_gl_shadow::UNIT);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            // The window's own drawing expects these.
            gl.depth_mask(true);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);
            gl.bind_vertex_array(None);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.smooth));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.plain));
            let [w, h] = size;
            let (what, how) = (glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, what, how);
        }
        self.drawn = Some(frame.clone());
        Ok(())
    }
}

impl Programs {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                body: Program::new(gl, &shader::body_vertex(), &shader::body_fragment())?,
                back: Program::new(gl, shader::COVER_VERTEX, shader::BACK_FRAGMENT)?,
                show: Program::new(gl, shader::COVER_VERTEX, shader::SHOW_FRAGMENT)?,
                empty: gl.create_vertex_array()?,
            })
        }
    }
}

impl Target {
    unsafe fn new(gl: &glow::Context, size: [i32; 2]) -> Result<Self, String> {
        let [width, height] = size;
        unsafe {
            let wanted = SMOOTHING[usize::from(width * height > SMALL)];
            let samples = wanted.min(gl.get_parameter_i32(glow::MAX_SAMPLES));
            let smooth = gl.create_framebuffer()?;
            let smooth_buffers = [gl.create_renderbuffer()?, gl.create_renderbuffer()?];
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(smooth));
            for (buffer, format, place) in [
                (smooth_buffers[0], glow::RGBA8, glow::COLOR_ATTACHMENT0),
                (
                    smooth_buffers[1],
                    glow::DEPTH_COMPONENT24,
                    glow::DEPTH_ATTACHMENT,
                ),
            ] {
                let kind = glow::RENDERBUFFER;
                gl.bind_renderbuffer(kind, Some(buffer));
                gl.renderbuffer_storage_multisample(kind, samples, format, width, height);
                gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, place, kind, Some(buffer));
            }
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            let smooth_state = gl.check_framebuffer_status(glow::FRAMEBUFFER);

            let plain = gl.create_framebuffer()?;
            let picture = gl.create_texture()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(plain));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(picture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            for (what, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
            }
            let place = glow::COLOR_ATTACHMENT0;
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, place, glow::TEXTURE_2D, Some(picture), 0);
            let plain_state = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let target = Self {
                size,
                smooth,
                smooth_buffers,
                plain,
                picture,
            };
            if [smooth_state, plain_state] == [glow::FRAMEBUFFER_COMPLETE; 2] {
                Ok(target)
            } else {
                target.delete(gl);
                Err("The graphics card refused the picture the character is drawn in.".into())
            }
        }
    }

    unsafe fn delete(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_framebuffer(self.smooth);
            gl.delete_framebuffer(self.plain);
            for buffer in self.smooth_buffers {
                gl.delete_renderbuffer(buffer);
            }
            gl.delete_texture(self.picture);
        }
    }
}

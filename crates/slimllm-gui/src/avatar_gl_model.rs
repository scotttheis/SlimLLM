//! One character's points, pictures and bones on the GPU. The module rule of `avatar_gl`
//! holds here too: the OpenGL context must be current.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::glow::{self, HasContext as _};
use slimllm_avatar::{AlphaMode, HOLDS, Held, Material, Model, Part, Reds, Texture, Wrap};

use crate::avatar_gl::Frame;
use crate::avatar_gl_material::{self, Pictures};
use crate::avatar_gl_program::Program;
use slimllm_avatar::glam::Mat4;

use crate::avatar_gl_shadow;
use crate::avatar_lighting::{LAMP, Lighting};

pub struct GpuModel {
    model: Arc<Model>,
    parts: Vec<GpuPart>,
    pictures: Vec<glow::Texture>,
    /// The frame's own pictures, after those of the file.
    extra: Vec<(Arc<Texture>, glow::Texture)>,
    /// For materials without a picture.
    white: glow::Texture,
    bones: glow::Texture,
    /// The parts, in the order they are drawn.
    order: Vec<usize>,
}

struct GpuPart {
    points: glow::VertexArray,
    /// Points and normals (they change with the face), the rest, and the triangles.
    buffers: [glow::Buffer; 3],
    corners: i32,
    /// The smoothed skin's own numbers, if it has them.
    supple: Option<glow::Buffer>,
    /// The face shapes the points were last uploaded with.
    weights: Vec<f32>,
}

fn bytes(numbers: &[f32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_ne_bytes()).collect()
}

/// For each point its shares, then the bones after the fourth.
fn supple_numbers(held: &[Held]) -> Vec<f32> {
    let one = |held: &Held| {
        let more = [held.joints[4], held.joints[5]].map(f32::from);
        held.shares.into_iter().flatten().chain(more)
    };
    held.iter().flat_map(one).collect()
}

/// Solid parts first, then cut-outs, then see-through ones in the file's own order.
fn order(model: &Model) -> Vec<usize> {
    let key = |&at: &usize| {
        let part: &Part = &model.parts[at];
        let material = part.material.map(|m| &model.materials[m]);
        match material {
            Some(m) if m.alpha == AlphaMode::Blend => (2, !m.depth_write, m.queue),
            Some(m) if m.alpha != AlphaMode::Opaque => (1, false, 0),
            _ => (0, false, 0),
        }
    };
    let mut order: Vec<usize> = (0..model.parts.len()).collect();
    order.sort_by_key(key);
    order
}

impl GpuModel {
    pub(crate) unsafe fn new(
        gl: &glow::Context,
        model: &Arc<Model>,
        reds: &Reds,
    ) -> Result<Self, String> {
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let white = Texture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
                ..Texture::default()
            };
            let made = Self {
                white: picture(gl, &white)?,
                bones: gl.create_texture()?,
                pictures: model
                    .textures
                    .iter()
                    .map(|t| picture(gl, t))
                    .collect::<Result<_, _>>()?,
                parts: model
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(at, p)| GpuPart::new(gl, p, reds.get(at).map_or(&[], Vec::as_slice)))
                    .collect::<Result<_, _>>()?,
                extra: Vec::new(),
                order: order(model),
                model: Arc::clone(model),
            };
            gl.bind_texture(glow::TEXTURE_2D, None);
            Ok(made)
        }
    }

    pub(crate) fn holds(&self, model: &Arc<Model>) -> bool {
        Arc::ptr_eq(&self.model, model)
    }

    pub(crate) fn delete(self, gl: &glow::Context) {
        // SAFETY: the context is current (module rule); none of these is used again.
        unsafe {
            let extra = self.extra.into_iter().map(|(_, texture)| texture);
            let all = self.pictures.into_iter().chain(extra);
            for texture in all.chain([self.white, self.bones]) {
                gl.delete_texture(texture);
            }
            for part in self.parts {
                gl.delete_vertex_array(part.points);
                for buffer in part.buffers.into_iter().chain(part.supple) {
                    gl.delete_buffer(buffer);
                }
            }
        }
    }

    /// Uploads every bone and tells where each part's own ones start.
    unsafe fn upload_bones(&self, gl: &glow::Context, frame: &Frame) -> Vec<i32> {
        let mut rows: Vec<f32> = Vec::new();
        let mut skins: HashMap<usize, i32> = HashMap::new();
        let mut first = Vec::with_capacity(self.parts.len());
        for part in &self.model.parts {
            let here = (rows.len() / 16) as i32;
            let start = match part.skin {
                Some(skin) => *skins.entry(skin).or_insert(here),
                None => here,
            };
            if start == here {
                for joint in frame.pose.joints(&self.model, part) {
                    rows.extend(joint.to_cols_array());
                }
            }
            first.push(start);
        }
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.bones));
            for (what, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA32F as i32,
                4,
                (rows.len() / 16) as i32,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&bytes(&rows))),
            );
        }
        first
    }

    /// Uploads the pictures of `frame` that are not there yet, and drops those it left.
    unsafe fn upload_extra(&mut self, gl: &glow::Context, frame: &Frame) -> Result<(), String> {
        let same = self.extra.iter().zip(frame.extra.iter());
        let same = same.take_while(|((have, _), want)| Arc::ptr_eq(have, want));
        let same = same.count();
        unsafe {
            for (_, texture) in self.extra.drain(same..) {
                gl.delete_texture(texture);
            }
            gl.active_texture(glow::TEXTURE0);
            for new in &frame.extra[same..] {
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                self.extra.push((Arc::clone(new), picture(gl, new)?));
            }
        }
        Ok(())
    }

    /// `height` of the picture, in pixels.
    pub(crate) unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        program: &Program,
        frame: &Frame,
        height: i32,
        // Draw only the depths, as seen through this; see-through parts cast no shadow.
        depths: Option<&Mat4>,
    ) -> Result<(), String> {
        let view = &frame.view;
        unsafe { self.upload_extra(gl, frame)? };
        let extra: Vec<glow::Texture> = self.extra.iter().map(|(_, t)| *t).collect();
        let pictures = Pictures {
            all: &self.pictures,
            extra: &extra,
            white: self.white,
        };
        unsafe {
            for (at, part) in self.parts.iter_mut().enumerate() {
                let weights = frame.weights.get(at).map_or(&[][..], Vec::as_slice);
                part.set_face(gl, &self.model.parts[at], weights);
            }
            program.use_it(gl);
            avatar_gl_material::name_units(gl, program);
            gl.active_texture(glow::TEXTURE0);
            let first_bone = self.upload_bones(gl, frame);
            program.matrix(gl, "camera", depths.unwrap_or(&view.matrix));
            program.number(gl, "span", view.span);
            program.number(gl, "pixel", view.span / height as f32);
            program.three(gl, "eye", view.eye.to_array());
            program.three(gl, "light", view.light.to_array());
            program.three(gl, "light_color", frame.light);
            let lighting = if depths.is_some() {
                // Flat reads no shadows while they are being drawn.
                Lighting::Flat
            } else {
                frame.lighting
            };
            program.whole(gl, "lighting", lighting.number());
            let [right, up, back] = view.facing;
            program.three(gl, "view_right", right.to_array());
            program.three(gl, "view_up", up.to_array());
            program.three(gl, "view_back", back.to_array());
            let lamp = frame.lighting.lamp().unwrap_or(LAMP);
            program.three(gl, "lamp", lamp.normalize().to_array());
            program.matrix(gl, "lamp_view", &frame.shadow);
            program.whole(gl, "lamp_depth", avatar_gl_shadow::UNIT as i32);
            program.three(gl, "red", [frame.red[0], frame.red[1], 0.0]);
            gl.front_face(glow::CCW);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            let look = |at: usize| {
                let material = self.model.parts[at].material?;
                let mut painted = frame.paints.iter();
                let painted = painted.find(|(m, _)| *m == material).map(|(_, now)| now);
                painted.or_else(|| self.model.materials.get(material))
            };
            // What was made see-through comes after everything behind it.
            let turned = |at: &usize| {
                let own = self.model.parts[*at].material;
                let own = own.map(|m| self.model.materials[m].alpha);
                let clear = |alpha| alpha == Some(AlphaMode::Blend);
                clear(look(*at).map(|m| m.alpha)) && !clear(own)
            };
            let (late, first): (Vec<usize>, Vec<usize>) = self
                .order
                .iter()
                .filter(|at| !frame.hidden.contains(at))
                .partition(|at| turned(at));
            for at in first.into_iter().chain(late) {
                let part = &self.parts[at];
                let material = look(at);
                if depths.is_some() && material.is_some_and(|m| m.alpha == AlphaMode::Blend) {
                    continue;
                }
                avatar_gl_material::surface(gl, program, pictures, material, frame.time);
                program.whole(gl, "first_bone", first_bone[at]);
                program.whole(gl, "supple", i32::from(part.supple.is_some()));
                gl.bind_vertex_array(Some(part.points));
                gl.draw_elements(glow::TRIANGLES, part.corners, glow::UNSIGNED_INT, 0);
                let toon = material.and_then(Material::toon);
                let outline = toon.and_then(|toon| toon.outline.as_ref());
                if let Some(outline) = outline.filter(|_| depths.is_none()) {
                    avatar_gl_material::outline(gl, program, outline);
                    gl.draw_elements(glow::TRIANGLES, part.corners, glow::UNSIGNED_INT, 0);
                }
            }
            avatar_gl_material::release_units(gl);
        }
        Ok(())
    }
}

impl GpuPart {
    unsafe fn new(gl: &glow::Context, part: &Part, reds: &[[f32; 2]]) -> Result<Self, String> {
        let mut rest = Vec::with_capacity(part.positions.len() * 12);
        let points = part.uvs.iter().zip(&part.joints).zip(&part.weights);
        for (at, ((uv, joints), weights)) in points.enumerate() {
            rest.extend(uv);
            let own = part.supple.get(at).map(|held| held.joints);
            let joints = own.map_or(*joints, |all| [all[0], all[1], all[2], all[3]]);
            rest.extend(joints.map(f32::from));
            rest.extend(weights);
            rest.extend(reds.get(at).copied().unwrap_or_default());
        }
        let corners: Vec<u8> = part.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
        unsafe {
            let supple = (!part.supple.is_empty()).then(|| gl.create_buffer());
            let made = Self {
                supple: supple.transpose()?,
                points: gl.create_vertex_array()?,
                buffers: [
                    gl.create_buffer()?,
                    gl.create_buffer()?,
                    gl.create_buffer()?,
                ],
                corners: i32::try_from(part.indices.len()).map_err(|e| e.to_string())?,
                weights: Vec::new(),
            };
            gl.bind_vertex_array(Some(made.points));
            made.upload_points(gl, part, &[]);
            let attribute = |place: u32, size: i32, stride: i32, at: i32| {
                gl.enable_vertex_attrib_array(place);
                gl.vertex_attrib_pointer_f32(place, size, glow::FLOAT, false, stride * 4, at * 4);
            };
            attribute(0, 3, 6, 0);
            attribute(1, 3, 6, 3);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(made.buffers[1]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes(&rest), glow::STATIC_DRAW);
            attribute(2, 2, 12, 0);
            attribute(3, 4, 12, 2);
            attribute(4, 4, 12, 6);
            attribute(5, 2, 12, 10);
            if let Some(supple) = made.supple {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(supple));
                let numbers = bytes(&supple_numbers(&part.supple));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &numbers, glow::STATIC_DRAW);
                let long = HOLDS as i32 * 4 + 2;
                for i in 0..HOLDS as i32 {
                    attribute(6 + i as u32, 4, long, i * 4);
                }
                attribute(12, 2, long, HOLDS as i32 * 4);
            }
            let kind = glow::ELEMENT_ARRAY_BUFFER;
            gl.bind_buffer(kind, Some(made.buffers[2]));
            gl.buffer_data_u8_slice(kind, &corners, glow::STATIC_DRAW);
            // The triangles stay with the vertex array, so let go of that one first.
            gl.bind_vertex_array(None);
            gl.bind_buffer(kind, None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(made)
        }
    }

    unsafe fn upload_points(&self, gl: &glow::Context, part: &Part, weights: &[f32]) {
        let mut points = Vec::new();
        part.mix(weights, &mut points);
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.buffers[0]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes(&points), glow::DYNAMIC_DRAW);
        }
    }

    /// Mixes the face shapes again, only for a part whose shapes changed.
    unsafe fn set_face(&mut self, gl: &glow::Context, part: &Part, weights: &[f32]) {
        let changed = (0..self.weights.len().max(weights.len())).any(|i| {
            let at = |list: &[f32]| list.get(i).copied().unwrap_or(0.0);
            at(&self.weights) != at(weights)
        });
        if changed {
            unsafe { self.upload_points(gl, part, weights) };
            self.weights = weights.to_vec();
        }
    }
}

unsafe fn picture(gl: &glow::Context, from: &Texture) -> Result<glow::Texture, String> {
    let wrap = |mode: Wrap| match mode {
        Wrap::Repeat => glow::REPEAT,
        Wrap::Mirror => glow::MIRRORED_REPEAT,
        Wrap::Clamp => glow::CLAMP_TO_EDGE,
    };
    let near = if from.nearest {
        glow::NEAREST
    } else {
        glow::LINEAR
    };
    let format = if from.numbers {
        glow::RGBA8
    } else {
        glow::SRGB8_ALPHA8
    };
    let kind = glow::TEXTURE_2D;
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(kind, Some(texture));
        gl.tex_image_2d(
            kind,
            0,
            format as i32,
            from.width as i32,
            from.height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&from.rgba)),
        );
        gl.generate_mipmap(kind);
        for (what, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
            (glow::TEXTURE_MAG_FILTER, near),
            (glow::TEXTURE_WRAP_S, wrap(from.repeat[0])),
            (glow::TEXTURE_WRAP_T, wrap(from.repeat[1])),
        ] {
            gl.tex_parameter_i32(kind, what, value as i32);
        }
        Ok(texture)
    }
}

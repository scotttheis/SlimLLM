//! A loaded character, the same shape whichever VRM version it came from.

use crate::supple::Held;
use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};

use crate::constraint::Constraint;
use crate::lookat::LookAt;
use crate::spring::Springs;

#[derive(Debug, Default)]
pub struct Model {
    pub info: Info,
    pub nodes: Vec<Node>,
    /// Node numbers with every parent before its children.
    pub order: Vec<usize>,
    pub(crate) constraints: Vec<Constraint>,
    pub(crate) springs: Springs,
    pub(crate) extras: crate::extras::Extras,
    /// How far the skin is averaged, in metres, if the file asks for it ([`crate::supple`]).
    pub(crate) supple: Option<f32>,
    pub parts: Vec<Part>,
    pub skins: Vec<Skin>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    /// VRM 1.0 bone names (`leftUpperArm`) to nodes.
    pub bones: BTreeMap<String, usize>,
    /// Faces, by VRM 1.0 name (`happy`, `aa`) or the file's own.
    pub expressions: Vec<Expression>,
    /// The meshes' own face shapes, one by one, by the name the file gives them.
    pub shapes: Vec<Expression>,
    pub look_at: LookAt,
    /// VRM 0.x characters face away from the viewer and are turned around.
    pub faces_away: bool,
}

/// Who made the character and what may be done with it, as the file says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub title: String,
    pub authors: Vec<String>,
    pub licence: String,
    /// `1.0` or `0.x`.
    pub vrm: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Transform {
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
    /// The outfit that brought this bone; `None` for the character's own.
    pub outfit: Option<usize>,
}

#[derive(Debug, Default)]
pub struct Skin {
    pub joints: Vec<usize>,
    /// One for each joint.
    pub inverse_bind: Vec<Mat4>,
}

/// One mesh piece with one material. All point lists have the same length.
#[derive(Debug, Default)]
pub struct Part {
    pub node: usize,
    pub skin: Option<usize>,
    pub material: Option<usize>,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<[f32; 2]>,
    /// Places in the skin's `joints`, always in range; zero without a skin.
    pub joints: Vec<[u16; 4]>,
    /// Add up to one.
    pub weights: Vec<[f32; 4]>,
    /// How the points are held if the skin smooths itself; else empty.
    pub supple: Vec<Held>,
    /// Three for each triangle, always in range.
    pub indices: Vec<u32>,
    pub morphs: Vec<Morph>,
    /// Not of the character: something it holds in some motions ([`crate::add_hammer`]).
    pub prop: bool,
    /// The outfit it belongs to, from 0 ([`crate::add_outfit`]); `None` is the character's own.
    pub outfit: Option<usize>,
}

/// A face shape of one part: only the points it moves.
#[derive(Debug, Default)]
pub struct Morph {
    /// Point, move, change of its normal.
    pub moves: Vec<(u32, Vec3, Vec3)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlphaMode {
    Opaque,
    /// Points fainter than this are left out.
    Mask(f32),
    Blend,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureRef {
    /// A place in [`Model::textures`].
    pub texture: usize,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Linear colour and opacity.
    pub color: [f32; 4],
    pub color_texture: Option<TextureRef>,
    /// Linear; may be brighter than one.
    pub glow: [f32; 3],
    pub glow_texture: Option<TextureRef>,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    /// A see-through material that still hides what is behind it.
    pub depth_write: bool,
    /// See-through materials are drawn in this order.
    pub queue: i32,
    /// Fine surface detail (a normal map), and how strong it is.
    pub detail_texture: Option<TextureRef>,
    pub detail: f32,
    /// 0 is a mirror, 1 has no shine. Used by the lighting that follows Blender.
    pub roughness: f32,
    pub shading: Shading,
}

/// How light falls on a material.
#[derive(Clone, Debug, PartialEq)]
pub enum Shading {
    /// Like a real surface: light fades softly into shadow.
    Soft,
    /// Its own colours, whatever the light.
    Unlit,
    /// Anime shading.
    Toon(Box<Toon>),
}

/// Anime shading, with the values of VRM's MToon. Colours are linear.
#[derive(Clone, Debug, PartialEq)]
pub struct Toon {
    pub shade: [f32; 3],
    pub shade_texture: Option<TextureRef>,
    /// Moves the edge of the shadow; the picture (red) times `shift_scale` is added.
    pub shift: f32,
    pub shift_texture: Option<TextureRef>,
    pub shift_scale: f32,
    /// 1 is a hard edge between light and shadow, 0 a soft one.
    pub toony: f32,
    pub matcap: [f32; 3],
    pub matcap_texture: Option<TextureRef>,
    /// Light on the edges of the figure.
    pub rim: [f32; 3],
    pub rim_power: f32,
    pub rim_lift: f32,
    /// How much the rim and the matcap follow the light's colour.
    pub rim_mix: f32,
    pub rim_texture: Option<TextureRef>,
    pub outline: Option<Outline>,
    pub motion: Motion,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// Metres, or parts of the picture's height when `on_screen`.
    pub width: f32,
    pub on_screen: bool,
    /// Green makes it thinner.
    pub width_texture: Option<TextureRef>,
    pub color: [f32; 3],
    /// 0 is the plain colour, 1 the colour times what it goes around.
    pub mix: f32,
}

/// Pictures that move over the surface by themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// Picture widths and heights for each second.
    pub slide: [f32; 2],
    /// Radians for each second.
    pub spin: f32,
    /// Blue slows it down.
    pub mask: Option<TextureRef>,
}

impl Motion {
    #[must_use]
    pub fn moves(&self) -> bool {
        self.slide != [0.0; 2] || self.spin != 0.0
    }
}

impl Material {
    #[must_use]
    pub fn toon(&self) -> Option<&Toon> {
        match &self.shading {
            Shading::Toon(toon) => Some(toon),
            _ => None,
        }
    }

    pub(crate) fn toon_mut(&mut self) -> Option<&mut Toon> {
        match &mut self.shading {
            Shading::Toon(toon) => Some(toon),
            _ => None,
        }
    }

    /// Where its pictures lie on the surface; the matcap does not lie on it.
    pub(crate) fn placed(&mut self) -> impl Iterator<Item = &mut TextureRef> {
        let matcap = self.toon().and_then(|toon| toon.matcap_texture);
        let mut left = matcap.is_some();
        self.pictures().filter_map(move |(used, _)| {
            if left && Some(*used) == matcap {
                left = false;
                return None;
            }
            Some(used)
        })
    }

    /// Every picture it uses, and whether that one holds numbers instead of colours.
    pub(crate) fn pictures(&mut self) -> impl Iterator<Item = (&mut TextureRef, bool)> {
        let mut used = vec![
            (&mut self.color_texture, false),
            (&mut self.glow_texture, false),
            (&mut self.detail_texture, true),
        ];
        if let Shading::Toon(toon) = &mut self.shading {
            used.extend([
                (&mut toon.shade_texture, false),
                (&mut toon.shift_texture, true),
                (&mut toon.matcap_texture, false),
                (&mut toon.rim_texture, false),
                (&mut toon.motion.mask, true),
            ]);
            if let Some(outline) = &mut toon.outline {
                used.push((&mut outline.width_texture, true));
            }
        }
        used.into_iter()
            .filter_map(|(used, numbers)| Some((used.as_mut()?, numbers)))
    }
}

/// An unpacked picture.
#[derive(Clone, Debug, Default)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub repeat: [Wrap; 2],
    /// Hard pixel edges instead of smooth ones.
    pub nearest: bool,
    /// Holds numbers, not sRGB colours.
    pub numbers: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expression {
    pub name: String,
    /// One of the names VRM defines, not the file's own.
    pub standard: bool,
    /// On or off, nothing between.
    pub binary: bool,
    /// Mesh node, face shape number, strength from 0 to 1.
    pub morphs: Vec<(usize, usize, f32)>,
    /// Colours it changes and pictures it shifts.
    pub paints: Vec<Paint>,
    /// What it does to a blink, a talking mouth and the gaze while it shows.
    pub blink: Override,
    pub mouth: Override,
    pub look: Override,
}

/// What a face does to a material (its place in [`Model::materials`]), at full strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    /// Linear colour, and opacity for [`Tone::Color`].
    Tint(usize, Tone, [f32; 4]),
    /// Offset and scale of every picture that lies on the surface.
    Place(usize, [f32; 2], [f32; 2]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Color,
    Glow,
    Shade,
    Matcap,
    Rim,
    Outline,
}

/// What a face does to another movement of the same place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Override {
    /// The file does not tell; like `None`.
    #[default]
    Unsaid,
    None,
    /// Stops it, however weak the face is.
    Block,
    /// Weakens it by this share of the face's strength; 1 when the file asks for it.
    Blend(f32),
}

impl Model {
    #[must_use]
    pub fn expression(&self, name: &str) -> Option<&Expression> {
        self.expressions
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// A face, or one of the meshes' own shapes.
    #[must_use]
    pub fn face(&self, name: &str) -> Option<&Expression> {
        self.expression(name).or_else(|| {
            let mut shapes = self.shapes.iter();
            shapes.find(|shape| shape.name.eq_ignore_ascii_case(name))
        })
    }

    /// Whether any of its pictures move by themselves, so it must be drawn again and again.
    #[must_use]
    pub fn moves(&self) -> bool {
        let mut toons = self.materials.iter().filter_map(Material::toon);
        toons.any(|toon| toon.motion.moves())
    }

    #[must_use]
    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|part| part.indices.len() / 3).sum()
    }
}

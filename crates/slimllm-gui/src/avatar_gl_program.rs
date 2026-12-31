//! A GPU program and the places of its settings. The module rule of `avatar_gl` holds here
//! too: the OpenGL context must be current.

use std::collections::HashMap;

use eframe::glow::{self, HasContext as _};
use slimllm_avatar::glam::Mat4;

pub struct Program {
    id: glow::Program,
    places: HashMap<String, glow::UniformLocation>,
}

impl Program {
    pub(crate) unsafe fn new(
        gl: &glow::Context,
        vertex: &str,
        fragment: &str,
    ) -> Result<Self, String> {
        unsafe {
            let id = gl.create_program()?;
            let mut stages = Vec::new();
            for (kind, source) in [
                (glow::VERTEX_SHADER, vertex),
                (glow::FRAGMENT_SHADER, fragment),
            ] {
                let stage = gl.create_shader(kind)?;
                gl.shader_source(stage, source);
                gl.compile_shader(stage);
                if !gl.get_shader_compile_status(stage) {
                    return Err(gl.get_shader_info_log(stage));
                }
                gl.attach_shader(id, stage);
                stages.push(stage);
            }
            gl.link_program(id);
            for stage in stages {
                gl.detach_shader(id, stage);
                gl.delete_shader(stage);
            }
            if !gl.get_program_link_status(id) {
                return Err(gl.get_program_info_log(id));
            }
            let mut places = HashMap::new();
            for at in 0..gl.get_active_uniforms(id) {
                if let Some(setting) = gl.get_active_uniform(id, at)
                    && let Some(place) = gl.get_uniform_location(id, &setting.name)
                {
                    places.insert(setting.name, place);
                }
            }
            Ok(Self { id, places })
        }
    }

    /// Everything below changes the program that is in use, so call this first.
    pub(crate) unsafe fn use_it(&self, gl: &glow::Context) {
        unsafe { gl.use_program(Some(self.id)) };
    }

    /// `None` is ignored by OpenGL: a driver may leave out what a program does not need.
    fn place(&self, name: &str) -> Option<&glow::UniformLocation> {
        self.places.get(name)
    }

    pub(crate) unsafe fn whole(&self, gl: &glow::Context, name: &str, value: i32) {
        unsafe { gl.uniform_1_i32(self.place(name), value) };
    }

    pub(crate) unsafe fn number(&self, gl: &glow::Context, name: &str, value: f32) {
        unsafe { gl.uniform_1_f32(self.place(name), value) };
    }

    pub(crate) unsafe fn three(&self, gl: &glow::Context, name: &str, value: [f32; 3]) {
        unsafe { gl.uniform_3_f32_slice(self.place(name), &value) };
    }

    pub(crate) unsafe fn four(&self, gl: &glow::Context, name: &str, value: [f32; 4]) {
        unsafe { gl.uniform_4_f32_slice(self.place(name), &value) };
    }

    pub(crate) unsafe fn matrix(&self, gl: &glow::Context, name: &str, value: &Mat4) {
        let value = value.to_cols_array();
        unsafe { gl.uniform_matrix_4_f32_slice(self.place(name), false, &value) };
    }
}

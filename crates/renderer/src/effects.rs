use crate::gpu::{link, plane_texture, texture};
use pixlr_engine::{BlendMode, Effects};
use serde::{Deserialize, Serialize};
use web_sys::{
    WebGl2RenderingContext as Gl, WebGlFramebuffer, WebGlProgram, WebGlTexture,
    WebGlUniformLocation,
};

/// On devices without worker WebGL2 these commands carry the same passes to the UI GPU.
/// Source planes stay resident during a gesture. Adjustments send uniforms and
/// liquify previews replace the bounded displacement grid.
#[derive(Serialize, Deserialize)]
pub enum FrameAction {
    Begin {
        size: (u32, u32),
    },
    Layer(EffectLayer),
    Adjust(Effects),
    WarpSource {
        size: (u32, u32),
        output_to_local: [[f32; 2]; 3],
    },
    WarpMask {
        size: (u32, u32),
    },
    Warp {
        size: (u32, u32),
        step: u32,
        effects: Effects,
    },
    Clear,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum EffectLayer {
    Backdrop,
    Selected { opacity: u8, blend: BlendMode },
    Above { opacity: u8, blend: BlendMode },
}

const PROCESS: &str = include_str!("effects.frag");

struct Plane {
    texture: WebGlTexture,
    kind: EffectLayer,
}

pub(super) struct Pipeline {
    gl: Gl,
    size: (u32, u32),
    program: WebGlProgram,
    framebuffers: [WebGlFramebuffer; 2],
    scratch: [WebGlTexture; 2],
    inputs: Vec<Plane>,
    output: Option<usize>,
    warp_source: Option<WebGlTexture>,
    warp_mask: Option<WebGlTexture>,
    warp_field: Option<WebGlTexture>,
    operation: Option<WebGlUniformLocation>,
    radius: Option<WebGlUniformLocation>,
    adjustments: Option<WebGlUniformLocation>,
    grayscale: Option<WebGlUniformLocation>,
    opacity: Option<WebGlUniformLocation>,
    mode: Option<WebGlUniformLocation>,
    present: Option<WebGlUniformLocation>,
}

impl Pipeline {
    pub fn new(gl: &Gl, size: (u32, u32)) -> Result<Self, String> {
        let program = link(gl, PROCESS)?;
        let scratch = [texture(gl, size, None)?, texture(gl, size, None)?];
        let attach = |texture| -> Result<WebGlFramebuffer, String> {
            let framebuffer = gl
                .create_framebuffer()
                .ok_or("Could not allocate a preview framebuffer.")?;
            gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&framebuffer));
            gl.framebuffer_texture_2d(
                Gl::FRAMEBUFFER,
                Gl::COLOR_ATTACHMENT0,
                Gl::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(Gl::FRAMEBUFFER);
            gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
            if status != Gl::FRAMEBUFFER_COMPLETE {
                gl.delete_framebuffer(Some(&framebuffer));
                return Err("The GPU could not allocate the adjustment surface.".into());
            }
            Ok(framebuffer)
        };
        let framebuffers = [attach(&scratch[0])?, attach(&scratch[1])?];
        gl.use_program(Some(&program));
        gl.uniform1i(
            gl.get_uniform_location(&program, "source_plane").as_ref(),
            0,
        );
        gl.uniform1i(gl.get_uniform_location(&program, "backdrop").as_ref(), 1);
        let uniform = |name| gl.get_uniform_location(&program, name);
        Ok(Self {
            operation: uniform("operation"),
            radius: uniform("radius"),
            adjustments: uniform("adjustments"),
            grayscale: uniform("grayscale"),
            opacity: uniform("opacity"),
            mode: uniform("mode"),
            present: uniform("present"),
            gl: gl.clone(),
            size,
            program,
            framebuffers,
            scratch,
            inputs: vec![],
            output: None,
            warp_source: None,
            warp_mask: None,
            warp_field: None,
        })
    }

    pub fn add(&mut self, kind: EffectLayer, pixels: &[u8]) -> Result<(), String> {
        let size = if pixels.len() == 4 { (1, 1) } else { self.size };
        let texture = texture(&self.gl, size, Some(pixels))?;
        self.inputs.push(Plane { texture, kind });
        Ok(())
    }

    fn pass(&self, target: usize, src: &WebGlTexture, back: Option<&WebGlTexture>, operation: i32) {
        let gl = &self.gl;
        gl.active_texture(Gl::TEXTURE1);
        // Both samplers must be complete even in the blur branch.
        gl.bind_texture(Gl::TEXTURE_2D, Some(back.unwrap_or(src)));
        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(src));
        gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&self.framebuffers[target]));
        gl.uniform1i(self.operation.as_ref(), operation);
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);
    }

    pub fn set_warp_source(
        &mut self,
        size: (u32, u32),
        mapping: [[f32; 2]; 3],
        pixels: &[u8],
    ) -> Result<(), String> {
        let gl = &self.gl;
        self.warp_source = Some(texture(gl, size, Some(pixels))?);
        gl.use_program(Some(&self.program));
        for (name, [x, y]) in ["warp_origin", "warp_x", "warp_y"].into_iter().zip(mapping) {
            gl.uniform2f(gl.get_uniform_location(&self.program, name).as_ref(), x, y);
        }
        Ok(())
    }
    pub fn set_warp_mask(&mut self, size: (u32, u32), pixels: &[u8]) -> Result<(), String> {
        self.warp_mask = Some(plane_texture(&self.gl, size, Some(pixels), true)?);
        Ok(())
    }
    pub fn warp(
        &mut self,
        size: (u32, u32),
        step: u32,
        bytes: &[u8],
        effects: Effects,
    ) -> Result<(), String> {
        let gl = &self.gl;
        if let Some(field) = &self.warp_field {
            gl.bind_texture(Gl::TEXTURE_2D, Some(field));
            gl.tex_sub_image_2d_with_i32_and_i32_and_u32_and_type_and_opt_u8_array(
                Gl::TEXTURE_2D,
                0,
                0,
                0,
                size.0 as i32,
                size.1 as i32,
                Gl::RGBA,
                Gl::UNSIGNED_BYTE,
                Some(bytes),
            )
            .map_err(crate::js_error)?;
        } else {
            self.warp_field = Some(texture(gl, size, Some(bytes))?);
        }
        let src = self.warp_source.as_ref().ok_or("Missing liquify source.")?;
        gl.use_program(Some(&self.program));
        gl.viewport(0, 0, self.size.0 as i32, self.size.1 as i32);
        for (unit, name, tex) in [
            (2, "warp_field", self.warp_field.as_ref()),
            (3, "warp_mask", self.warp_mask.as_ref()),
        ] {
            gl.active_texture(Gl::TEXTURE0 + unit);
            gl.bind_texture(Gl::TEXTURE_2D, tex);
            gl.uniform1i(
                gl.get_uniform_location(&self.program, name).as_ref(),
                unit as i32,
            );
        }
        gl.uniform1f(
            gl.get_uniform_location(&self.program, "warp_step").as_ref(),
            step as f32,
        );
        self.pass(0, src, None, 4);
        self.composite(effects, true)
    }
    pub fn render(&mut self, values: Effects) -> Result<(), String> {
        self.composite(values, false)
    }
    fn composite(&mut self, values: Effects, warped: bool) -> Result<(), String> {
        let gl = &self.gl;
        let [base, selected, above @ ..] = self.inputs.as_slice() else {
            return Err("The adjustment source was incomplete.".into());
        };
        let EffectLayer::Selected { opacity, blend } = selected.kind else {
            return Err("The adjustment target was unavailable.".into());
        };
        gl.use_program(Some(&self.program));
        gl.viewport(0, 0, self.size.0 as i32, self.size.1 as i32);
        gl.uniform1i(self.radius.as_ref(), i32::from(values.blur));
        let target = usize::from(warped);
        let original = if warped {
            &self.scratch[0]
        } else {
            &selected.texture
        };
        let source = if values.blur > 0 {
            self.pass(target, original, None, 0);
            self.pass(1 - target, &self.scratch[target], None, 1);
            &self.scratch[1 - target]
        } else {
            original
        };
        gl.uniform4f(
            self.adjustments.as_ref(),
            values.exposure,
            values.contrast,
            values.saturation,
            values.temperature,
        );
        gl.uniform1i(self.grayscale.as_ref(), i32::from(values.grayscale));
        self.set_blend(opacity, blend, above.is_empty());
        self.pass(target, source, Some(&base.texture), 2);
        let mut result = target;
        for (index, plane) in above.iter().enumerate() {
            let EffectLayer::Above { opacity, blend } = plane.kind else {
                return Err("Invalid adjustment stack.".into());
            };
            self.set_blend(opacity, blend, index + 1 == above.len());
            self.pass(1 - result, &plane.texture, Some(&self.scratch[result]), 3);
            result = 1 - result;
        }
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
        if gl.is_context_lost() || gl.get_error() != Gl::NO_ERROR {
            return Err("WebGL2 could not render the adjustment.".into());
        }
        self.output = Some(result);
        Ok(())
    }

    fn set_blend(&self, opacity: u8, blend: BlendMode, present: bool) {
        self.gl
            .uniform1f(self.opacity.as_ref(), f32::from(opacity) / 255.);
        self.gl.uniform1i(
            self.mode.as_ref(),
            match blend {
                BlendMode::Normal => 0,
                BlendMode::Multiply => 1,
                BlendMode::Screen => 2,
                BlendMode::Overlay => 3,
            },
        );
        self.gl.uniform1i(self.present.as_ref(), i32::from(present));
    }

    pub fn result(&self) -> Option<&WebGlTexture> {
        self.output.map(|i| &self.scratch[i])
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        for framebuffer in &self.framebuffers {
            self.gl.delete_framebuffer(Some(framebuffer));
        }
        self.gl.delete_program(Some(&self.program));
        for texture in self
            .scratch
            .iter()
            .chain(self.inputs.iter().map(|p| &p.texture))
            .chain(self.warp_source.iter())
            .chain(self.warp_mask.iter())
            .chain(self.warp_field.iter())
        {
            self.gl.delete_texture(Some(texture));
        }
    }
}

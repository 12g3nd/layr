use crate::{FrameAction, effects::Pipeline};
use pixlr_engine::Viewport;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
};
use wasm_bindgen::JsCast;
use web_sys::{
    HtmlCanvasElement, OffscreenCanvas, WebGl2RenderingContext as Gl, WebGlProgram, WebGlShader,
    WebGlTexture, WebGlUniformLocation,
};

pub enum Surface {
    Html(HtmlCanvasElement),
    Worker(OffscreenCanvas),
}

impl Surface {
    fn context(&self) -> Result<Gl, String> {
        let ctx = match self {
            Self::Html(c) => c.get_context("webgl2"),
            Self::Worker(c) => c.get_context("webgl2"),
        };
        ctx.map_err(super::js_error)?.and_then(|v| v.dyn_into().ok())
            .ok_or_else(|| "This device could not start WebGL2. Enable hardware acceleration and reopen the project.".into())
    }

    fn size(&self) -> (u32, u32) {
        match self {
            Self::Html(c) => (c.width(), c.height()),
            Self::Worker(c) => (c.width(), c.height()),
        }
    }

    fn resize(&self, w: u32, h: u32) {
        if self.size() == (w, h) {
            return;
        }
        match self {
            Self::Html(c) => {
                c.set_width(w);
                c.set_height(h);
            }
            Self::Worker(c) => {
                c.set_width(w);
                c.set_height(h);
            }
        }
    }
}

const VERTEX: &str = r#"#version 300 es
void main() {
    const vec2 triangle[3] = vec2[3](vec2(-1,-1), vec2(3,-1), vec2(-1,3));
    gl_Position = vec4(triangle[gl_VertexID], 0.0, 1.0);
}"#;
const FRAGMENT: &str = r#"#version 300 es
precision highp float;
uniform sampler2D source_image;
uniform vec2 stage, dimensions, pan;
uniform float scale, checker_size;
out vec4 color;
void main() {
    vec2 screen = vec2(gl_FragCoord.x, stage.y - gl_FragCoord.y);
    vec2 point = (screen - stage * 0.5 - pan) / scale + dimensions * 0.5;
    if (any(lessThan(point, vec2(0.0))) || any(greaterThanEqual(point, dimensions))) {
        color = vec4(0.0);
        return;
    }
    vec4 pixel = texture(source_image, point / dimensions);
    vec2 cell = floor(point * scale / checker_size);
    float checker = mix(0.165, 0.22, mod(cell.x + cell.y, 2.0));
    color = vec4(pixel.rgb + vec3(checker) * (1.0 - pixel.a), 1.0);
}"#;

fn shader(gl: &Gl, kind: u32, source: &str) -> Result<WebGlShader, String> {
    let shader = gl
        .create_shader(kind)
        .ok_or("Could not allocate a shader.")?;
    gl.shader_source(&shader, source);
    gl.compile_shader(&shader);
    if gl
        .get_shader_parameter(&shader, Gl::COMPILE_STATUS)
        .as_bool()
        != Some(true)
    {
        let message = gl
            .get_shader_info_log(&shader)
            .unwrap_or_else(|| "Shader compilation failed.".into());
        gl.delete_shader(Some(&shader));
        return Err(message);
    }
    Ok(shader)
}

pub(super) fn link(gl: &Gl, fragment_src: &str) -> Result<WebGlProgram, String> {
    let program = gl
        .create_program()
        .ok_or("Could not allocate the WebGL program.")?;
    let vertex = shader(gl, Gl::VERTEX_SHADER, VERTEX)?;
    let fragment = shader(gl, Gl::FRAGMENT_SHADER, fragment_src)?;
    gl.attach_shader(&program, &vertex);
    gl.attach_shader(&program, &fragment);
    gl.link_program(&program);
    gl.delete_shader(Some(&vertex));
    gl.delete_shader(Some(&fragment));
    if gl
        .get_program_parameter(&program, Gl::LINK_STATUS)
        .as_bool()
        != Some(true)
    {
        return Err(gl
            .get_program_info_log(&program)
            .unwrap_or_else(|| "Could not link WebGL program.".into()));
    }
    Ok(program)
}

pub(super) fn texture(
    gl: &Gl,
    size: (u32, u32),
    pixels: Option<&[u8]>,
) -> Result<WebGlTexture, String> {
    plane_texture(gl, size, pixels, false)
}

pub(super) fn plane_texture(
    gl: &Gl,
    size: (u32, u32),
    pixels: Option<&[u8]>,
    single: bool,
) -> Result<WebGlTexture, String> {
    gl.active_texture(Gl::TEXTURE0);
    let channels = if single { 1 } else { 4 };
    if pixels.is_some_and(|data| data.len() != size.0 as usize * size.1 as usize * channels) {
        return Err("Invalid preview texture dimensions.".into());
    }
    let texture = gl
        .create_texture()
        .ok_or("Could not allocate the image texture.")?;
    gl.bind_texture(Gl::TEXTURE_2D, Some(&texture));
    for axis in [Gl::TEXTURE_WRAP_S, Gl::TEXTURE_WRAP_T] {
        gl.tex_parameteri(Gl::TEXTURE_2D, axis, Gl::CLAMP_TO_EDGE as i32);
    }
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MIN_FILTER, Gl::LINEAR as i32);
    gl.tex_parameteri(Gl::TEXTURE_2D, Gl::TEXTURE_MAG_FILTER, Gl::NEAREST as i32);
    gl.pixel_storei(Gl::UNPACK_ALIGNMENT, 1);
    gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
        Gl::TEXTURE_2D,
        0,
        if single { Gl::R8 } else { Gl::RGBA } as i32,
        size.0 as i32,
        size.1 as i32,
        0,
        if single { Gl::RED } else { Gl::RGBA },
        Gl::UNSIGNED_BYTE,
        pixels,
    )
    .map_err(super::js_error)?;
    if gl.get_error() != Gl::NO_ERROR {
        return Err("The GPU could not store this image.".into());
    }
    Ok(texture)
}

pub struct Gpu {
    surface: Surface,
    size: Cell<(u32, u32)>,
    dimensions: Option<WebGlUniformLocation>,
    effects: RefCell<Option<Pipeline>>,
    gl: Gl,
    program: WebGlProgram,
    texture: WebGlTexture,
    stage: Option<WebGlUniformLocation>,
    pan: Option<WebGlUniformLocation>,
    scale: Option<WebGlUniformLocation>,
    checker_size: Option<WebGlUniformLocation>,
}

// The canonical raster keeps unassociated color, including RGB behind alpha zero.
// Only the upload is premultiplied so filtering translucent edges is correct.
fn upload_pixels(rgba: &[u8]) -> Cow<'_, [u8]> {
    let (texels, _) = rgba.as_chunks::<4>();
    if texels.iter().all(|pixel| pixel[3] == 255) {
        return Cow::Borrowed(rgba);
    }
    let mut pixels = rgba.to_vec();
    let (texels, _) = pixels.as_chunks_mut::<4>();
    for pixel in texels {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Cow::Owned(pixels)
}

impl Gpu {
    pub fn new(surface: Surface, size: (u32, u32), pixels: &[u8]) -> Result<Self, String> {
        let gl = surface.context()?;
        let limit = gl
            .get_parameter(Gl::MAX_TEXTURE_SIZE)
            .map_err(super::js_error)?
            .as_f64()
            .unwrap_or(0.0) as u32;
        if size.0 > limit || size.1 > limit {
            return Err(format!(
                "This GPU accepts images up to {limit} px per side."
            ));
        }
        gl.disable(Gl::DITHER);
        let program = link(&gl, FRAGMENT)?;
        let texture = texture(&gl, size, Some(&upload_pixels(pixels)))?;
        gl.use_program(Some(&program));
        gl.uniform1i(
            gl.get_uniform_location(&program, "source_image").as_ref(),
            0,
        );
        gl.uniform2f(
            gl.get_uniform_location(&program, "dimensions").as_ref(),
            size.0 as f32,
            size.1 as f32,
        );
        Ok(Self {
            surface,
            size: Cell::new(size),
            dimensions: gl.get_uniform_location(&program, "dimensions"),
            effects: RefCell::new(None),
            stage: gl.get_uniform_location(&program, "stage"),
            pan: gl.get_uniform_location(&program, "pan"),
            scale: gl.get_uniform_location(&program, "scale"),
            checker_size: gl.get_uniform_location(&program, "checker_size"),
            gl,
            program,
            texture,
        })
    }

    /// Replace the composite without reallocating its texture or relinking the shaders.
    pub fn update_pixels(&self, size: (u32, u32), pixels: &[u8]) -> Result<(), String> {
        let gl = &self.gl;
        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.texture));
        let data = upload_pixels(pixels);
        if data.len() != size.0 as usize * size.1 as usize * 4 {
            return Err("The preview size does not match its pixels.".into());
        }
        if self.size.get() != size {
            gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
                Gl::TEXTURE_2D,
                0,
                Gl::RGBA as i32,
                size.0 as i32,
                size.1 as i32,
                0,
                Gl::RGBA,
                Gl::UNSIGNED_BYTE,
                Some(&data),
            )
            .map_err(super::js_error)?;
            self.size.set(size);
        } else {
            gl.tex_sub_image_2d_with_i32_and_i32_and_u32_and_type_and_opt_u8_array(
                Gl::TEXTURE_2D,
                0,
                0,
                0,
                size.0 as i32,
                size.1 as i32,
                Gl::RGBA,
                Gl::UNSIGNED_BYTE,
                Some(&data),
            )
            .map_err(super::js_error)?;
        }
        if gl.get_error() != Gl::NO_ERROR || gl.is_context_lost() {
            return Err(
                "The GPU could not update the preview. Reopen the project to restore it.".into(),
            );
        }
        Ok(())
    }

    pub fn effect_frame(&self, frame: FrameAction, pixels: &[u8]) -> Result<(), String> {
        let mut pipeline = self.effects.borrow_mut();
        match frame {
            FrameAction::Begin { size } => {
                *pipeline = None;
                *pipeline = Some(Pipeline::new(&self.gl, size)?);
            }
            FrameAction::Layer(layer) => pipeline
                .as_mut()
                .ok_or("Missing preview surface.")?
                .add(layer, pixels)?,
            FrameAction::WarpSource {
                size,
                output_to_local,
            } => pipeline
                .as_mut()
                .ok_or("Missing liquify surface.")?
                .set_warp_source(size, output_to_local, pixels)?,
            FrameAction::WarpMask { size } => pipeline
                .as_mut()
                .ok_or("Missing liquify surface.")?
                .set_warp_mask(size, pixels)?,
            FrameAction::Warp {
                size,
                step,
                effects,
            } => pipeline
                .as_mut()
                .ok_or("Missing liquify surface.")?
                .warp(size, step, pixels, effects)?,
            FrameAction::Adjust(effects) => pipeline
                .as_mut()
                .ok_or("Missing preview surface.")?
                .render(effects)?,
            FrameAction::Clear => *pipeline = None,
        }
        Ok(())
    }

    pub fn draw(&self, v: Viewport) -> Result<(), String> {
        if self.gl.is_context_lost() {
            return Err(
                "The graphics context was lost. Return home and reopen the project.".into(),
            );
        }
        if v.width == 0 || v.height == 0 {
            return Ok(());
        }
        let dpr = v.dpr.clamp(0.25, 8.0);
        let w = (f64::from(v.width) * dpr).round().max(1.0) as u32;
        let h = (f64::from(v.height) * dpr).round().max(1.0) as u32;
        self.surface.resize(w, h);
        let gl = &self.gl;
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
        gl.use_program(Some(&self.program));
        gl.active_texture(Gl::TEXTURE0);
        let effects = self.effects.borrow();
        let texture = effects
            .as_ref()
            .and_then(|pipeline| pipeline.result())
            .unwrap_or(&self.texture);
        gl.bind_texture(Gl::TEXTURE_2D, Some(texture));
        let size = self.size.get();
        gl.uniform2f(self.dimensions.as_ref(), size.0 as f32, size.1 as f32);
        gl.viewport(0, 0, w as i32, h as i32);
        gl.uniform2f(self.stage.as_ref(), w as f32, h as f32);
        gl.uniform2f(
            self.pan.as_ref(),
            (v.pan_x * dpr) as f32,
            (v.pan_y * dpr) as f32,
        );
        gl.uniform1f(self.scale.as_ref(), (v.zoom * dpr).max(0.0001) as f32);
        gl.uniform1f(self.checker_size.as_ref(), (8.0 * dpr) as f32);
        gl.draw_arrays(Gl::TRIANGLES, 0, 3);
        Ok(())
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.gl.delete_texture(Some(&self.texture));
        self.gl.delete_program(Some(&self.program));
    }
}

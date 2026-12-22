//! Draws the wallpaper and the glass on the graphics card, with the shader the Android app uses too (`assets/look/glass.glsl`).

use std::sync::{Arc, Mutex};

use eframe::egui::{PaintCallback, PaintCallbackInfo, Pos2, Rect, Shape};
use eframe::egui_glow::{CallbackFn, ShaderVersion};
use eframe::glow::{self, HasContext as _};

use crate::theme::{Colours, PICTURES, SAMPLES, THEMES};

/// How far shadow and light reach around the glass (points).
const REACH: f32 = 14.0;

const VERTEX: &str = "uniform vec4 uArea; uniform vec2 uScreen; out vec2 vAt;
void main() {
    vAt = mix(uArea.xy, uArea.zw, vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)));
    gl_Position = vec4(vAt.x / uScreen.x * 2.0 - 1.0, 1.0 - vAt.y / uScreen.y * 2.0, 0.0, 1.0);
}";

/// The beginning and the end of the fragment shader; `glass.glsl` stands in between.
const HEAD: &str = "in vec2 vAt; out vec4 oColour;
uniform sampler2D uFrom, uTo;
uniform vec4 uView, uPart, uRect, uState;
uniform vec3 uMain, uGlint, uWave;
uniform vec2 uLight;
uniform float uFade, uVivid, uShape, uRound, uKind, uFill, uClear, uPix;
vec3 picture(vec2 uv) { return mix(texture(uFrom, uv).rgb, texture(uTo, uv).rgb, uFade); }
";
const TAIL: &str = "\nvoid main() { oColour = uKind < -0.5 ? wall(vAt) : glass(vAt); }";

/// What a theme looks like at this moment: between two of them while the colours change.
#[derive(Clone, Copy)]
pub struct Skin {
    pub colours: Colours,
    pub from: usize,
    pub to: usize,
    pub fade: f32,
    /// 0 grey, 1 in colour.
    pub vivid: f32,
}

/// The samples lie in four columns, in the order of the themes.
pub const SAMPLE_COLUMNS: usize = 4;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Wallpaper,
    Raised,
    /// Lies deeper, and is lit from the left up to this x.
    Groove(f32),
}

/// One thing to draw. The names are those of the shader.
#[derive(Clone, Copy)]
pub struct Pane {
    pub skin: Skin,
    pub kind: Kind,
    pub rect: Rect,
    pub view: Rect,
    pub round: f32,
    pub chosen: f32,
    pub near: f32,
    pub press: f32,
    pub enabled: bool,
    pub light: Pos2,
    pub wave: (Pos2, f32),
    /// Shows nothing but this theme, from the sheet of samples.
    pub sample: Option<usize>,
}

pub struct Glass {
    program: glow::Program,
    vertices: glow::VertexArray,
    /// Unpacked when they are needed. The key is the theme, or `SHEET` for the samples.
    pictures: Mutex<Vec<(usize, Picture)>>,
}

const SHEET: usize = usize::MAX;

#[derive(Clone, Copy)]
struct Picture {
    texture: glow::Texture,
    shape: f32,
}

impl Glass {
    /// Needs OpenGL 3.1 or OpenGL ES 3.0. Without that the app draws flat buttons.
    pub fn new(gl: &glow::Context) -> Result<Arc<Self>, String> {
        let version = ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return Err("OpenGL is too old".into());
        }
        let start = format!("{}precision highp float;\nprecision highp int;\n", version.version_declaration());
        let fragment = [&start, HEAD, include_str!("../assets/look/glass.glsl"), TAIL].concat();
        // SAFETY: plain OpenGL calls on the thread of the window, whose context is current.
        unsafe {
            let program = gl.create_program()?;
            for (kind, source) in [(glow::VERTEX_SHADER, start.clone() + VERTEX), (glow::FRAGMENT_SHADER, fragment)] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            Ok(Arc::new(Self { program, vertices: gl.create_vertex_array()?, pictures: Mutex::default() }))
        }
    }

    pub fn shape(self: &Arc<Self>, pane: Pane) -> Shape {
        let glass = self.clone();
        let rect = if pane.kind == Kind::Wallpaper { pane.rect } else { pane.rect.expand(REACH) };
        Shape::Callback(PaintCallback {
            rect,
            callback: Arc::new(CallbackFn::new(move |info, painter| glass.paint(painter.gl(), &info, &pane))),
        })
    }

    /// Keeps only the pictures of `needed`, because each takes 10 MB on the graphics card.
    fn picture(&self, gl: &glow::Context, index: usize, needed: [usize; 2]) -> Option<Picture> {
        let mut pictures = self.pictures.lock().unwrap();
        if let Some((_, p)) = pictures.iter().find(|(k, _)| *k == index) {
            return Some(*p);
        }
        let (width, height, pixels) = decode(if index == SHEET { SAMPLES } else { PICTURES[index].1 }).ok()?;
        // SAFETY: as in `new`; `pixels` has the size that is stated, and nobody uses a picture that is not needed.
        unsafe {
            pictures.retain(|(k, p)| {
                let keep = index == SHEET || *k == SHEET || needed.contains(k);
                if !keep {
                    gl.delete_texture(p.texture);
                }
                keep
            });
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let data = glow::PixelUnpackData::Slice(Some(&pixels));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB8 as i32, width as i32, height as i32, 0, glow::RGB, glow::UNSIGNED_BYTE, data);
            gl.generate_mipmap(glow::TEXTURE_2D);
            for (key, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
            }
            let picture = Picture { texture, shape: width as f32 / height as f32 };
            pictures.push((index, picture));
            Some(picture)
        }
    }

    fn paint(&self, gl: &glow::Context, info: &PaintCallbackInfo, pane: &Pane) {
        let [width, height] = info.screen_size_px;
        let ppp = info.pixels_per_point;
        let area = if pane.kind == Kind::Wallpaper { pane.rect } else { pane.rect.expand(REACH) };
        let (kind, fill) = match pane.kind {
            Kind::Wallpaper => (-1.0, 0.0),
            Kind::Raised => (0.0, 0.0),
            Kind::Groove(x) => (1.0, x),
        };
        let Skin { colours: Colours { main, glint }, from, to, fade, vivid } = pane.skin;
        let rows = THEMES.len().div_ceil(SAMPLE_COLUMNS) as f32;
        let part = pane.sample.map_or([0.0, 0.0, 1.0, 1.0], |i| {
            let (w, h) = (1.0 / SAMPLE_COLUMNS as f32, 1.0 / rows);
            [(i % SAMPLE_COLUMNS) as f32 * w, (i / SAMPLE_COLUMNS) as f32 * h, w, h]
        });
        let (from, to) = if pane.sample.is_some() { (SHEET, SHEET) } else { (from, to) };
        // SAFETY: as in `new`. egui sets its own state again after a callback.
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            let new = self.picture(gl, to, [from, to]);
            gl.bind_texture(glow::TEXTURE_2D, new.map(|p| p.texture));
            gl.active_texture(glow::TEXTURE0);
            let old = self.picture(gl, from, [from, to]);
            gl.bind_texture(glow::TEXTURE_2D, old.map(|p| p.texture));
            gl.viewport(0, 0, width as i32, height as i32);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vertices));
            let at = |name| gl.get_uniform_location(self.program, name);
            let set = |name, v: &[f32]| match *v {
                [x] => gl.uniform_1_f32(at(name).as_ref(), x),
                [x, y] => gl.uniform_2_f32(at(name).as_ref(), x, y),
                [x, y, z] => gl.uniform_3_f32(at(name).as_ref(), x, y, z),
                [x, y, z, w] => gl.uniform_4_f32(at(name).as_ref(), x, y, z, w),
                _ => unreachable!("a uniform has one to four parts"),
            };
            let place = |r: Rect| [r.left(), r.top(), r.width(), r.height()];
            gl.uniform_1_i32(at("uFrom").as_ref(), 0);
            gl.uniform_1_i32(at("uTo").as_ref(), 1);
            set("uFade", &[fade]);
            set("uVivid", &[vivid]);
            set("uPart", &part);
            set("uShape", &[new.map_or(1.0, |p| p.shape) * part[2] / part[3]]);
            set("uArea", &[area.left(), area.top(), area.right(), area.bottom()]);
            set("uScreen", &[width as f32 / ppp, height as f32 / ppp]);
            set("uView", &place(pane.view));
            set("uRect", &place(pane.rect));
            set("uRound", &[pane.round]);
            set("uState", &[pane.chosen, pane.near, pane.press, pane.enabled as u8 as f32]);
            set("uLight", &[pane.light.x, pane.light.y]);
            set("uWave", &[pane.wave.0.x, pane.wave.0.y, pane.wave.1]);
            set("uMain", &main);
            set("uGlint", &glint);
            set("uKind", &[kind]);
            set("uFill", &[fill]);
            set("uClear", &[pane.sample.is_some() as u8 as f32]);
            set("uPix", &[ppp]);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
    }

    pub fn destroy(&self, gl: &glow::Context) {
        // SAFETY: as in `new`; the window calls this once, at its end.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.vertices);
            for (_, picture) in self.pictures.lock().unwrap().drain(..) {
                gl.delete_texture(picture.texture);
            }
        }
    }
}

/// Width, height and the pixels of a picture, three bytes each.
pub fn decode(jpeg: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut decoder = zune_jpeg::JpegDecoder::new(zune_jpeg::zune_core::bytestream::ZCursor::new(jpeg));
    let pixels = decoder.decode().map_err(|e| e.to_string())?;
    match decoder.dimensions() {
        Some((w, h)) if pixels.len() == 3 * w * h => Ok((w, h, pixels)),
        size => Err(format!("not a colour picture: {size:?}")),
    }
}

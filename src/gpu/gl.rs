//! Paints with OpenGL ES 3 on Linux and WebGL 2 in browsers.
//!
//! Textures and targets keep their first row at the top. OpenGL counts window rows from the
//! bottom, so only the window is flipped, in the vertex shader and the scissor.
#![allow(unsafe_code)]
// SAFETY: Every call below goes to the context this module owns, on the thread that made it
// current, with objects the same context created. Slices passed to uploads cover the sizes given.
#![allow(clippy::undocumented_unsafe_blocks)]

#[cfg(target_os = "linux")]
use super::egl::Context;
use super::{
    bytes_of, shader_error, Attachment, Backend, BackendError, Batch, Filter, GlyphPage, Instance,
    Kind, Recording, TextureDesc, TextureSlot, Vertex, SAMPLING, SHARED_SHADER,
};
use glow::HasContext;
#[cfg(target_arch = "wasm32")]
use web_sys::WebGl2RenderingContext as Context;

const PRELUDE: &str = "#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
precision highp sampler2DArray;
#define OXI_CONST const
uniform sampler2DArray oxi_page;
uniform sampler2D oxi_glyphs;
uniform sampler2DArray oxi_palette;
";

const VERTEX_OUT: &str = "
uniform vec4 oxi_view;
uniform vec4 oxi_canvas;
out vec2 oxi_at;
out vec4 oxi_color;
flat out vec4 oxi_box;
flat out vec4 oxi_edge;
flat out uint oxi_paint;
void oxi_emit(OxiCorner corner, uint paint) {
    gl_Position = corner.position;
    oxi_at = corner.at;
    oxi_color = corner.color;
    oxi_box = corner.box;
    oxi_edge = corner.edge;
    oxi_paint = paint;
}
";

const INSTANCE_VERTEX: &str = "
layout(location = 0) in vec4 oxi_place;
layout(location = 1) in uvec4 oxi_raw;
layout(location = 2) in float oxi_angle;
layout(location = 3) in vec4 oxi_tint;
layout(location = 4) in uint oxi_kind;
#ifdef OXI_EFFECT
layout(location = 5) in vec4 oxi_params;
#endif
void main() {
    uint id = uint(gl_VertexID);
    vec2 page = vec2(textureSize(oxi_page, 0).xy);
    vec2 glyphs = vec2(textureSize(oxi_glyphs, 0));
    OxiCorner corner = oxi_instance(id, oxi_place, oxi_raw, oxi_angle, oxi_tint, oxi_kind,
                                    oxi_view, oxi_canvas, page, glyphs);
#ifdef OXI_EFFECT
    corner = oxi_effect(corner, id, oxi_raw, page, oxi_params);
#endif
    oxi_emit(corner, oxi_kind);
}
";

const QUAD_VERTEX: &str = "
layout(location = 0) in vec4 oxi_place;
layout(location = 1) in uvec4 oxi_raw;
layout(location = 3) in vec4 oxi_tint;
layout(location = 4) in uint oxi_kind;
void main() {
    vec2 page = vec2(textureSize(oxi_page, 0).xy);
    oxi_emit(oxi_quad(oxi_place.xy, oxi_place.zw, oxi_raw, oxi_tint, oxi_kind,
                      oxi_view, oxi_canvas, page), oxi_kind);
}
";

const FRAGMENT_IN: &str = "
in vec2 oxi_at;
in vec4 oxi_color;
flat in vec4 oxi_box;
flat in vec4 oxi_edge;
flat in uint oxi_paint;
layout(location = 0) out vec4 oxi_result;
";

const FRAGMENT: &str = "
void main() {
    uint kind = oxi_paint & 15u;
    vec2 at = clamp(oxi_at, oxi_box.xy, oxi_box.zw);
    if (kind == OXI_PICTURE) {
        oxi_result = oxi_color * oxi_sample(oxi_page, oxi_palette, at, oxi_paint);
    } else if (kind == OXI_GLYPH) {
        oxi_result = oxi_color * textureLod(oxi_glyphs, at, 0.0).r;
    } else {
        oxi_result = oxi_shape(oxi_paint, oxi_at, oxi_color, oxi_box, oxi_edge);
    }
}
";

/// Effect globals and sampling helper. Reset line numbers for compiler diagnostics.
const EFFECT_BEFORE: &str = "
vec4 params;
vec2 size;
vec4 picture(vec2 uv) {
    vec2 edge = 0.5 / size;
    vec2 at = oxi_box.xy + clamp(uv, edge, 1.0 - edge) * oxi_box.zw;
    return oxi_sample(oxi_page, oxi_palette, at, oxi_paint);
}
#line 1
";

const EFFECT_AFTER: &str = "
void main() {
    params = oxi_edge;
    size = floor(oxi_box.zw * vec2(textureSize(oxi_page, 0).xy) + 0.5);
    oxi_result = effect(oxi_at) * oxi_color;
}
";

const PAGE_UNIT: u32 = 0;
const GLYPH_UNIT: u32 = 1;
const PALETTE_UNIT: u32 = 2;

struct Program {
    id: glow::Program,
    view: Option<glow::UniformLocation>,
    canvas: Option<glow::UniformLocation>,
}

struct Texture {
    id: glow::Texture,
    desc: TextureDesc,
    /// Present on targets.
    framebuffer: Option<glow::Framebuffer>,
}

/// Owns an unshared context. The browser presents its canvas automatically.
pub(crate) struct Gl {
    gl: glow::Context,
    /// Dropped after `gl`, whose functions belong to it.
    #[cfg(target_os = "linux")]
    context: Context,
    instances: Program,
    quads: Program,
    effects: Vec<Program>,
    textures: Vec<Option<Texture>>,
    /// Keeps both array samplers complete even when a batch uses no picture or palette.
    nothing: glow::Texture,
    glyphs: glow::Texture,
    stream: glow::Buffer,
    /// Index buffer capacity in quads.
    indexed: u32,
    longest: u32,
    #[cfg(target_os = "linux")]
    presents: bool,
}

impl Gl {
    pub(crate) fn new(context: Context) -> Result<Self, BackendError> {
        unsafe {
            #[cfg(target_os = "linux")]
            let gl = glow::Context::from_loader_function(|name| context.function(name));
            #[cfg(target_arch = "wasm32")]
            let gl = glow::Context::from_webgl2_context(context);
            let vertex = [PRELUDE, SHARED_SHADER, VERTEX_OUT];
            let name = "built into Oxirea";
            let fragment = [PRELUDE, SHARED_SHADER, SAMPLING, FRAGMENT_IN, FRAGMENT].concat();
            // Instances and quads share one compiled fragment shader.
            let fragment = shader(&gl, name, glow::FRAGMENT_SHADER, &fragment)?;
            let link = |main: &str| program(&gl, name, &(vertex.concat() + main), fragment);
            let (instances, quads) = (link(INSTANCE_VERTEX)?, link(QUAD_VERTEX)?);
            gl.delete_shader(fragment);
            // This vertex array stays bound for the life of the context. Its element buffer
            // binding is how `index_quads` and indexed draws share `corners` without rebinding.
            let array = gl.create_vertex_array().map_err(BackendError)?;
            gl.bind_vertex_array(Some(array));
            let stream = gl.create_buffer().map_err(BackendError)?;
            let corners = gl.create_buffer().map_err(BackendError)?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(corners));
            for unused in 0..=4 {
                gl.enable_vertex_attrib_array(unused);
            }
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            // Glyph rows need byte alignment. Strided uploads must also restore
            // UNPACK_ROW_LENGTH to zero for later tightly packed `update_rows` calls.
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            let longest = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) as u32;
            let nothing = gl.create_texture().map_err(BackendError)?;
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(nothing));
            gl.tex_storage_3d(glow::TEXTURE_2D_ARRAY, 1, glow::RGBA8, 1, 1, 1);
            let glyphs = gl.create_texture().map_err(BackendError)?;
            let mut this = Self {
                gl,
                #[cfg(target_os = "linux")]
                context,
                instances,
                quads,
                effects: Vec::new(),
                textures: Vec::new(),
                nothing,
                glyphs,
                stream,
                indexed: 0,
                longest,
                #[cfg(target_os = "linux")]
                presents: false,
            };
            this.replace_glyphs(1)?;
            this.check("setting up")?;
            Ok(this)
        }
    }

    fn check(&self, what: &str) -> Result<(), BackendError> {
        match unsafe { self.gl.get_error() } {
            glow::NO_ERROR => Ok(()),
            code => Err(BackendError(format!(
                "OpenGL error {code:#06x} while {what}"
            ))),
        }
    }

    fn put(&mut self, slot: TextureSlot, texture: Texture) {
        let slot = slot as usize;
        if self.textures.len() <= slot {
            self.textures.resize_with(slot + 1, || None);
        }
        self.textures[slot] = Some(texture);
    }

    /// Creates storage with undefined contents and leaves it bound.
    fn allocate(&self, desc: TextureDesc) -> Result<glow::Texture, BackendError> {
        unsafe {
            let id = self.gl.create_texture().map_err(BackendError)?;
            let kind = glow::TEXTURE_2D_ARRAY;
            self.gl.bind_texture(kind, Some(id));
            let [w, h, d] = [desc.width, desc.height, desc.layers].map(|v| v as i32);
            self.gl.tex_storage_3d(kind, 1, glow::RGBA8, w, h, d);
            let filter = match desc.filter {
                Filter::Nearest => glow::NEAREST,
                Filter::Linear => glow::LINEAR,
            };
            set_sampling(&self.gl, kind, filter);
            if let Err(error) = self.check("allocating a picture") {
                self.gl.delete_texture(id);
                return Err(error);
            }
            Ok(id)
        }
    }

    fn replace_glyphs(&mut self, size: u32) -> Result<(), BackendError> {
        unsafe {
            let gl = &self.gl;
            gl.delete_texture(self.glyphs);
            self.glyphs = gl.create_texture().map_err(BackendError)?;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.glyphs));
            let size = size as i32;
            gl.tex_storage_2d(glow::TEXTURE_2D, 1, glow::R8, size, size);
            set_sampling(gl, glow::TEXTURE_2D, glow::LINEAR);
        }
        Ok(())
    }

    /// Makes sure `count` quads can be drawn with the shared index buffer.
    fn index_quads(&mut self, count: u32) {
        if count <= self.indexed {
            return;
        }
        self.indexed = count.next_power_of_two().max(256);
        let indices: Vec<u8> = (0..self.indexed)
            .flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner))
            .flat_map(u32::to_ne_bytes)
            .collect();
        unsafe {
            self.gl
                .buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &indices, glow::STATIC_DRAW);
        }
    }

    fn draw(&self, batch: &Batch, canvas: [f32; 4], params: usize, vertices: usize) {
        let gl = &self.gl;
        let program = match batch.kind {
            Kind::Instances => &self.instances,
            Kind::Effect(effect) => &self.effects[effect as usize],
            Kind::Quads => &self.quads,
        };
        let (stride, start, divisor) = match batch.kind {
            Kind::Quads => (size_of::<Vertex>(), vertices, 0),
            _ => (size_of::<Instance>(), 0, 1),
        };
        let first = batch.first as usize * if divisor == 0 { 4 } else { 1 };
        let start = (start + first * stride) as i32;
        let stride = stride as i32;
        unsafe {
            gl.use_program(Some(program.id));
            gl.uniform_4_f32_slice(program.view.as_ref(), &batch.view);
            gl.uniform_4_f32_slice(program.canvas.as_ref(), &canvas);
            // Both layouts begin with four floats and four shorts and end with color and paint.
            gl.vertex_attrib_pointer_f32(0, 4, glow::FLOAT, false, stride, start);
            gl.vertex_attrib_pointer_i32(1, 4, glow::UNSIGNED_SHORT, stride, start + 16);
            gl.vertex_attrib_pointer_f32(2, 1, glow::FLOAT, false, stride, start + 24);
            let tail = start + stride - 8;
            gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_BYTE, true, stride, tail);
            gl.vertex_attrib_pointer_i32(4, 1, glow::UNSIGNED_INT, stride, tail + 4);
            for attribute in 0..=5 {
                gl.vertex_attrib_divisor(attribute, divisor);
            }
            let count = batch.count as i32;
            match batch.kind {
                Kind::Quads => {
                    gl.draw_elements(glow::TRIANGLES, count * 6, glow::UNSIGNED_INT, 0);
                }
                Kind::Instances => gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count),
                Kind::Effect(_) => {
                    let start = (params + batch.params as usize * 16) as i32;
                    gl.enable_vertex_attrib_array(5);
                    gl.vertex_attrib_pointer_f32(5, 4, glow::FLOAT, false, 16, start);
                    gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, count);
                    gl.disable_vertex_attrib_array(5);
                }
            }
        }
    }
}

#[cfg(all(test, feature = "testkit", target_os = "linux"))]
#[test]
fn rejected_upload_does_not_claim_the_texture_slot() {
    let mut gl = Gl::new(Context::offscreen().unwrap()).unwrap();
    let desc = TextureDesc {
        width: 1,
        height: 1,
        layers: 1,
        filter: Filter::Nearest,
    };
    // Two complete rows exceed the one-row allocation. Retry with the larger size.
    let rows = [vec![255; 8]];
    assert!(gl.create_pictures(0, desc, 1, &rows).is_err());
    let larger = TextureDesc { height: 2, ..desc };
    gl.create_pictures(0, larger, 1, &rows).unwrap();
    // A rejected update must leave the existing allocation usable.
    assert!(gl.update_rows(0, 1, &[0; 8]).is_err());
    gl.update_rows(0, 1, &[0; 4]).unwrap();
}

impl Backend for Gl {
    fn max_texture_size(&self) -> u32 {
        self.longest
    }

    fn create_pictures(
        &mut self,
        slot: TextureSlot,
        desc: TextureDesc,
        stride: u32,
        pages: &[Vec<u8>],
    ) -> Result<(), BackendError> {
        let id = self.allocate(desc)?;
        let row = stride as usize * 4;
        unsafe {
            let gl = &self.gl;
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, stride as i32);
            for (layer, page) in pages.iter().enumerate() {
                gl.tex_sub_image_3d(
                    glow::TEXTURE_2D_ARRAY,
                    0,
                    0,
                    0,
                    layer as i32,
                    desc.width as i32,
                    (page.len() / row) as i32,
                    1,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(page)),
                );
            }
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        }
        if let Err(error) = self.check("uploading pictures") {
            unsafe { self.gl.delete_texture(id) };
            return Err(error);
        }
        self.put(
            slot,
            Texture {
                id,
                desc,
                framebuffer: None,
            },
        );
        Ok(())
    }

    fn update_rows(
        &mut self,
        slot: TextureSlot,
        top: u32,
        pixels: &[u8],
    ) -> Result<(), BackendError> {
        let texture = self.textures[slot as usize].as_ref().expect("a live slot");
        let width = texture.desc.width as usize;
        // SAFETY: The caller supplies complete RGBA8 rows from this slot's staging buffer.
        unsafe {
            let kind = glow::TEXTURE_2D_ARRAY;
            self.gl.bind_texture(kind, Some(texture.id));
            self.gl.tex_sub_image_3d(
                kind,
                0,
                0,
                top as i32,
                0,
                width as i32,
                (pixels.len() / (width * 4)) as i32,
                1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
        }
        self.check("updating a picture")
    }

    fn create_target(&mut self, slot: TextureSlot, desc: TextureDesc) -> Result<(), BackendError> {
        let id = self.allocate(desc)?;
        unsafe {
            let gl = &self.gl;
            let framebuffer = gl.create_framebuffer().map_err(BackendError)?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            let color = glow::COLOR_ATTACHMENT0;
            gl.framebuffer_texture_layer(glow::FRAMEBUFFER, color, Some(id), 0, 0);
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            self.put(
                slot,
                Texture {
                    id,
                    desc,
                    framebuffer: Some(framebuffer),
                },
            );
        }
        self.check("creating a target")
    }

    fn destroy_texture(&mut self, slot: TextureSlot) {
        let texture = self.textures[slot as usize].take().expect("a live slot");
        unsafe {
            self.gl.delete_texture(texture.id);
            if let Some(framebuffer) = texture.framebuffer {
                self.gl.delete_framebuffer(framebuffer);
            }
        }
    }

    fn create_effect(&mut self, name: &str, source: &str) -> Result<(), BackendError> {
        let define = PRELUDE.replace(
            "#define OXI_CONST const",
            "#define OXI_CONST const\n#define OXI_EFFECT",
        );
        let vertex = [&define, SHARED_SHADER, VERTEX_OUT, INSTANCE_VERTEX].concat();
        let fragment = [
            &define,
            SAMPLING,
            FRAGMENT_IN,
            EFFECT_BEFORE,
            source,
            EFFECT_AFTER,
        ]
        .concat();
        let program = unsafe {
            let fragment = shader(&self.gl, name, glow::FRAGMENT_SHADER, &fragment)?;
            let program = program(&self.gl, name, &vertex, fragment);
            self.gl.delete_shader(fragment);
            program?
        };
        self.effects.push(program);
        Ok(())
    }

    fn upload_glyphs(&mut self, page: GlyphPage<'_>) -> Result<(), BackendError> {
        if page.new {
            self.replace_glyphs(page.size)?;
        }
        unsafe {
            let gl = &self.gl;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.glyphs));
            // Each subrectangle retains the full page stride, even when it starts mid-row.
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, page.size as i32);
            for part in page.parts {
                let start = (part[1] * page.size + part[0]) as usize;
                let end = start + ((part[3] - 1) * page.size + part[2]) as usize;
                let [x, y, width, height] = part.map(|edge| edge as i32);
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    x,
                    y,
                    width,
                    height,
                    glow::RED,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&page.pixels[start..end])),
                );
            }
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        }
        self.check("uploading glyphs")
    }

    fn begin(&mut self) {}

    fn paint(
        &mut self,
        attachment: Attachment,
        recording: &Recording,
    ) -> Result<bool, BackendError> {
        let framebuffer = match attachment {
            #[cfg(target_os = "linux")]
            Attachment::Window if !self.context.has_window() => return Ok(false),
            Attachment::Window => None,
            Attachment::Texture(slot) => self.textures[slot as usize]
                .as_ref()
                .and_then(|texture| texture.framebuffer),
        };
        let quads = recording.batches.iter().filter(|b| b.kind == Kind::Quads);
        self.index_quads(quads.map(|batch| batch.count).max().unwrap_or(0));
        let parts = [
            bytes_of(&recording.instances),
            bytes_of(&recording.params),
            bytes_of(&recording.vertices),
        ];
        let [width, height] = recording.size;
        let (w, h) = (2.0 / width as f32, 2.0 / height as f32);
        let canvas = match framebuffer {
            None => [w, -h, -1.0, 1.0],
            Some(_) => [w, h, -1.0, -1.0],
        };
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, framebuffer);
            gl.viewport(0, 0, width as i32, height as i32);
            gl.disable(glow::SCISSOR_TEST);
            let [r, g, b, a] = recording.clear;
            gl.clear_color(r, g, b, a);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::SCISSOR_TEST);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.stream));
            let total: usize = parts.iter().map(|part| part.len()).sum();
            // A fresh allocation, so the driver need not wait for the last frame to finish.
            gl.buffer_data_size(glow::ARRAY_BUFFER, total as i32, glow::STREAM_DRAW);
            let mut start = 0;
            for part in parts.iter().filter(|part| !part.is_empty()) {
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, start, part);
                start += part.len() as i32;
            }
            gl.active_texture(glow::TEXTURE0 + GLYPH_UNIT);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.glyphs));
            gl.active_texture(glow::TEXTURE0 + PALETTE_UNIT);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.nothing));
            gl.active_texture(glow::TEXTURE0 + PAGE_UNIT);
        }
        let (params, vertices) = (parts[0].len(), parts[0].len() + parts[1].len());
        let mut palette = None;
        for batch in &recording.batches {
            let page = batch
                .texture
                .and_then(|used| self.textures[used.slot as usize].as_ref())
                .map_or(self.nothing, |texture| texture.id);
            let [x, y, w, h] = batch.scissor.map(|v| v as i32);
            let y = if framebuffer.is_some() {
                y
            } else {
                height as i32 - y - h
            };
            unsafe {
                if palette != batch.palette {
                    palette = batch.palette;
                    let table = palette
                        .and_then(|used| self.textures[used.slot as usize].as_ref())
                        .map_or(self.nothing, |texture| texture.id);
                    self.gl.active_texture(glow::TEXTURE0 + PALETTE_UNIT);
                    self.gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(table));
                    self.gl.active_texture(glow::TEXTURE0 + PAGE_UNIT);
                }
                self.gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(page));
                self.gl.scissor(x, y, w, h);
            }
            self.draw(batch, canvas, params, vertices);
        }
        #[cfg(target_os = "linux")]
        if attachment == Attachment::Window {
            self.presents = true;
        }
        self.check("painting")?;
        Ok(true)
    }

    fn end(&mut self) {
        #[cfg(target_os = "linux")]
        if std::mem::take(&mut self.presents) {
            self.context.present();
        }
    }

    #[cfg(feature = "testkit")]
    fn finish(&mut self) {
        unsafe { self.gl.finish() };
    }

    fn read_target(&mut self, slot: TextureSlot) -> Result<Vec<u8>, BackendError> {
        let texture = self.textures[slot as usize].as_ref().expect("a live slot");
        let desc = texture.desc;
        let mut pixels = vec![0; (desc.width * desc.height * 4) as usize];
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, texture.framebuffer);
            self.gl.read_pixels(
                0,
                0,
                desc.width as i32,
                desc.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
        }
        self.check("reading a picture")?;
        Ok(pixels)
    }
}

/// Configures edge clamping and filtering for textures without mipmaps.
///
/// # Safety
///
/// `gl` must be current and a texture bound to `kind`.
unsafe fn set_sampling(gl: &glow::Context, kind: u32, filter: u32) {
    let clamp = glow::CLAMP_TO_EDGE;
    for (name, value) in [
        (glow::TEXTURE_MIN_FILTER, filter),
        (glow::TEXTURE_MAG_FILTER, filter),
        (glow::TEXTURE_WRAP_S, clamp),
        (glow::TEXTURE_WRAP_T, clamp),
    ] {
        unsafe { gl.tex_parameter_i32(kind, name, value as i32) };
    }
}

/// Compiles a shader stage and labels compiler errors with `name`.
///
/// # Safety
///
/// `gl` must be current.
unsafe fn shader(
    gl: &glow::Context,
    name: &str,
    kind: u32,
    source: &str,
) -> Result<glow::Shader, BackendError> {
    unsafe {
        let shader = gl.create_shader(kind).map_err(BackendError)?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(shader_error(name, &log));
        }
        Ok(shader)
    }
}

/// Links the program, assigns sampler units and labels errors with `name`.
/// The caller retains ownership of `fragment` and can reuse it across programs.
///
/// # Safety
///
/// `gl` must be current and `fragment` must be a live fragment shader in that context.
unsafe fn program(
    gl: &glow::Context,
    name: &str,
    vertex: &str,
    fragment: glow::Shader,
) -> Result<Program, BackendError> {
    unsafe {
        let vertex = shader(gl, name, glow::VERTEX_SHADER, vertex)?;
        let id = gl.create_program().map_err(BackendError)?;
        gl.attach_shader(id, vertex);
        gl.attach_shader(id, fragment);
        // GL defers deletion while the shader is attached, so linking can still use it.
        gl.delete_shader(vertex);
        gl.link_program(id);
        if !gl.get_program_link_status(id) {
            let log = gl.get_program_info_log(id);
            gl.delete_program(id);
            return Err(shader_error(name, &log));
        }
        gl.use_program(Some(id));
        let sampler = |name, unit: u32| {
            gl.uniform_1_i32(gl.get_uniform_location(id, name).as_ref(), unit as i32);
        };
        sampler("oxi_page", PAGE_UNIT);
        sampler("oxi_glyphs", GLYPH_UNIT);
        sampler("oxi_palette", PALETTE_UNIT);
        Ok(Program {
            id,
            view: gl.get_uniform_location(id, "oxi_view"),
            canvas: gl.get_uniform_location(id, "oxi_canvas"),
        })
    }
}

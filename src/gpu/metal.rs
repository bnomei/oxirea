//! Paints with Metal on macOS and iOS.
//!
//! Windows and render targets share a pixel format, so each shader pair needs only one pipeline.
//! Uploads to private textures run in queue order, after earlier frames finish reading them.
#![allow(unsafe_code)]
// SAFETY: All objects belong to the same device. Buffer ranges fit their allocations, and
// Metal copies data passed by pointer from local variables before the call returns.
#![allow(clippy::undocumented_unsafe_blocks)]

use super::{
    bytes_of, shader_error, Attachment, Backend, BackendError, Batch, Filter, GlyphPage, Instance,
    Kind, Recording, TextureDesc, TextureSlot, Vertex, SAMPLING, SHARED_SHADER,
};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{kCGColorSpaceSRGB, CGColorSpace};
use objc2_foundation::{NSString, NSUInteger};
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable,
    MTLGPUFamily, MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLResourceOptions, MTLSamplerDescriptor, MTLSamplerMinMagFilter,
    MTLSamplerState, MTLScissorRect, MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture,
    MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use std::ptr::{self, NonNull};

type Object<T> = Retained<ProtocolObject<T>>;
type Commands = Object<dyn MTLCommandBuffer>;
type Texture = Object<dyn MTLTexture>;

/// Number of render streams that can be in flight. Uploads and initial target clears
/// use separate command buffers.
const AHEAD: usize = 3;

/// GLSL type aliases and function overloads for shared shaders and effects.
const PRELUDE: &str = "#include <metal_stdlib>
using namespace metal;
typedef float2 vec2; typedef float3 vec3; typedef float4 vec4;
typedef int2 ivec2; typedef int3 ivec3; typedef int4 ivec4;
typedef uint2 uvec2; typedef uint3 uvec3; typedef uint4 uvec4;
typedef float2x2 mat2; typedef float3x3 mat3; typedef float4x4 mat4;
template <typename T> T mod(T x, T y) { return x - y * floor(x / y); }
template <typename T> T mod(T x, float y) { return x - y * floor(x / y); }
inline float mod(float x, float y) { return x - y * floor(x / y); }
template <typename T> T atan(T y, T x) { return atan2(y, x); }
template <typename T> T inversesqrt(T x) { return rsqrt(x); }
inline float uintBitsToFloat(uint bits) { return as_type<float>(bits); }
#define OXI_CONST constant
";

/// Vertex output layout shared by built-in and separately compiled effect fragments.
const PIXEL: &str = "
struct OxiPixel {
    float4 position [[position]];
    float2 at;
    float4 color;
    float4 box [[flat]];
    float4 edge [[flat]];
    uint paint [[flat]];
};
";

// Packed fields must match the Rust `Instance` and `Vertex` strides. The vertex functions
// read the stream directly, without a Metal vertex descriptor to translate its layout.
const VERTEX: &str = "
struct OxiInstance {
    packed_float4 place; packed_ushort4 raw; float angle; packed_uchar4 tint; uint paint;
};
struct OxiVertex {
    packed_float4 place; packed_ushort4 raw; packed_uchar4 tint; uint paint;
};
struct OxiView {
    float4 view; float4 canvas; float2 page; float2 glyphs;
};
static OxiPixel oxi_emit(OxiCorner corner, uint paint) {
    return {corner.position, corner.at, corner.color, corner.box, corner.edge, paint};
}
static float4 oxi_unit(uchar4 color) {
    return float4(color) / 255.0;
}
vertex OxiPixel oxi_vertex_instance(uint id [[vertex_id]], uint index [[instance_id]],
                                    device const OxiInstance *items [[buffer(0)]],
                                    constant OxiView &to [[buffer(1)]]) {
    OxiInstance item = items[index];
    return oxi_emit(oxi_instance(id, item.place, uint4(ushort4(item.raw)), item.angle,
                                 oxi_unit(item.tint), item.paint, to.view, to.canvas, to.page,
                                 to.glyphs), item.paint);
}
vertex OxiPixel oxi_vertex_effect(uint id [[vertex_id]], uint index [[instance_id]],
                                  device const OxiInstance *items [[buffer(0)]],
                                  constant OxiView &to [[buffer(1)]],
                                  device const packed_float4 *params [[buffer(2)]]) {
    OxiInstance item = items[index];
    uint4 raw = uint4(ushort4(item.raw));
    OxiCorner corner = oxi_instance(id, item.place, raw, item.angle, oxi_unit(item.tint),
                                    item.paint, to.view, to.canvas, to.page, to.glyphs);
    return oxi_emit(oxi_effect(corner, id, raw, to.page, params[index]), item.paint);
}
vertex OxiPixel oxi_vertex_quad(uint id [[vertex_id]],
                                device const OxiVertex *items [[buffer(0)]],
                                constant OxiView &to [[buffer(1)]]) {
    const uint corners[6] = {0, 1, 2, 0, 2, 3};
    OxiVertex item = items[id / 6 * 4 + corners[id % 6]];
    float4 place = item.place;
    return oxi_emit(oxi_quad(place.xy, place.zw, uint4(ushort4(item.raw)), oxi_unit(item.tint),
                             item.paint, to.view, to.canvas, to.page), item.paint);
}
";

/// The single glyph layer uses the same array type as pictures to avoid compiling a second
/// texture type.
const FRAGMENT: &str = "
fragment float4 oxi_fragment(OxiPixel in [[stage_in]],
                             texture2d_array<float> page [[texture(0)]],
                             texture2d_array<float> glyphs [[texture(1)]],
                             texture2d_array<float> palette [[texture(2)]],
                             sampler sampling [[sampler(0)]]) {
    constexpr sampler smooth(filter::linear, address::clamp_to_edge);
    uint kind = in.paint & 15u;
    if (kind == OXI_PICTURE) {
        float2 at = clamp(in.at, in.box.xy, in.box.zw);
        return in.color * oxi_sample(page, palette, sampling, at, in.paint);
    }
    if (kind == OXI_GLYPH) {
        float2 at = clamp(in.at, in.box.xy, in.box.zw);
        return in.color * glyphs.sample(smooth, at, 0u, level(0.0)).r;
    }
    return oxi_shape(in.paint, in.at, in.color, in.box, in.edge);
}
";

/// Effect functions become methods so they can access `size` and `params` like GLSL globals.
/// Passing the page by reference avoids compiling a texture copy for each effect.
const EFFECT_BEFORE: &str = "
struct OxiEffect {
    thread const texture2d_array<float> &oxi_page;
    thread const texture2d_array<float> &oxi_palette;
    sampler oxi_sampling;
    float4 oxi_box;
    uint oxi_paint;
    vec4 params;
    vec2 size;
    vec4 picture(vec2 uv) {
        vec2 edge = 0.5 / size;
        vec2 at = oxi_box.xy + clamp(uv, edge, 1.0 - edge) * oxi_box.zw;
        return oxi_sample(oxi_page, oxi_palette, oxi_sampling, at, oxi_paint);
    }
#line 1
";

const EFFECT_AFTER: &str = "
};
fragment float4 oxi_fragment(OxiPixel in [[stage_in]],
                             texture2d_array<float> page [[texture(0)]],
                             texture2d_array<float> palette [[texture(2)]],
                             sampler sampling [[sampler(0)]]) {
    float2 size = floor(in.box.zw * float2(page.get_width(), page.get_height()) + 0.5);
    OxiEffect run{page, palette, sampling, in.box, in.paint, in.edge, size};
    return run.effect(in.at) * in.color;
}
";

/// One RGBA8 texel holds four consecutive LCD bytes, including any row padding.
/// Read the channels before filtering or palette lookup. `params.xy` excludes padding.
pub(crate) const PACKED_LCD: &str = "
float4 effect(float2 uv) {
    uint2 pos = uint2(clamp(uv * params.xy, 0.0, params.xy - 1.0));
    float4 raw = oxi_page.read(uint2(pos.x >> 5, pos.y), 0u);
    uint byte = uint(raw[(pos.x >> 3) & 3u] * 255.0 + 0.5);
    uint bit = (byte >> (7u - (pos.x & 7u))) & 1u;
    if ((oxi_paint & 32u) != 0u) return oxi_palette.read(uint2(bit, 0), 0u);
    return float4(float3(float(bit)), 1.0);
}
";

struct Slot {
    texture: Texture,
    desc: TextureDesc,
    /// Writable pictures reuse this staging memory once the previous blit completes.
    upload: Option<(Object<dyn MTLBuffer>, Commands)>,
}

/// Shared storage for one submission's instances, effect parameters and vertices.
/// Passes append disjoint ranges. On the next trip around the ring, `begin` waits for
/// this stream's command buffer before letting the CPU overwrite those ranges.
#[derive(Default)]
struct Stream {
    buffer: Option<Object<dyn MTLBuffer>>,
    used: usize,
    commands: Option<Commands>,
}

/// One queue orders uploads, render passes and readback. Its default command buffers retain
/// their resources through completion, even if a texture slot or stream buffer is replaced.
pub(crate) struct Metal {
    device: Object<dyn MTLDevice>,
    queue: Object<dyn MTLCommandQueue>,
    /// The window's contents. `None` without a window.
    layer: Option<Retained<CAMetalLayer>>,
    /// All effect pipelines reuse the built-in vertex function.
    library: Object<dyn MTLLibrary>,
    instances: Object<dyn MTLRenderPipelineState>,
    quads: Object<dyn MTLRenderPipelineState>,
    effects: Vec<Object<dyn MTLRenderPipelineState>>,
    nearest: Object<dyn MTLSamplerState>,
    linear: Object<dyn MTLSamplerState>,
    textures: Vec<Option<Slot>>,
    /// Fallback for unbound picture and palette arguments.
    nothing: Texture,
    glyphs: Texture,
    streams: [Stream; AHEAD],
    current: usize,
    /// Acquired only for a window pass and held until `end` arranges presentation.
    drawable: Option<Object<dyn CAMetalDrawable>>,
}

/// A backend without a window.
#[cfg(feature = "testkit")]
pub(crate) fn offscreen() -> Result<Box<dyn Backend>, BackendError> {
    Ok(Box::new(Metal::new(None)?))
}

fn lacking(what: &str) -> BackendError {
    BackendError(format!("Metal has no {what}"))
}

fn size(width: usize, height: usize) -> MTLSize {
    MTLSize {
        width,
        height,
        depth: 1,
    }
}

fn origin(x: usize, y: usize) -> MTLOrigin {
    MTLOrigin { x, y, z: 0 }
}

impl Metal {
    pub(crate) fn new(layer: Option<Retained<CAMetalLayer>>) -> Result<Self, BackendError> {
        autoreleasepool(|_| {
            let device = MTLCreateSystemDefaultDevice().ok_or_else(|| lacking("device"))?;
            let queue = device.newCommandQueue().ok_or_else(|| lacking("queue"))?;
            if let Some(layer) = &layer {
                layer.setDevice(Some(&device));
                layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
                layer.setOpaque(true);
                // Without a color space, wide displays would show every color too vivid.
                let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
                layer.setColorspace(srgb.as_deref());
            }
            let source = [PRELUDE, SHARED_SHADER, SAMPLING, PIXEL, VERTEX, FRAGMENT].concat();
            let library = library(&device, &source).map_err(BackendError)?;
            let instances = pipeline(&device, &library, "oxi_vertex_instance", &library)?;
            let quads = pipeline(&device, &library, "oxi_vertex_quad", &library)?;
            let nearest = sampler(&device, MTLSamplerMinMagFilter::Nearest)?;
            let linear = sampler(&device, MTLSamplerMinMagFilter::Linear)?;
            let plain = MTLTextureUsage::ShaderRead;
            let one = TextureDesc {
                width: 1,
                height: 1,
                layers: 1,
                filter: Filter::Nearest,
            };
            let nothing = texture(&device, one, plain)?;
            let glyphs = glyph_texture(&device, 1)?;
            Ok(Self {
                device,
                queue,
                layer,
                library,
                instances,
                quads,
                effects: Vec::new(),
                nearest,
                linear,
                textures: Vec::new(),
                nothing,
                glyphs,
                streams: Default::default(),
                current: 0,
                drawable: None,
            })
        })
    }

    fn put(&mut self, slot: TextureSlot, texture: Texture, desc: TextureDesc) {
        let slot = slot as usize;
        if self.textures.len() <= slot {
            self.textures.resize_with(slot + 1, || None);
        }
        self.textures[slot] = Some(Slot {
            texture,
            desc,
            upload: None,
        });
    }

    fn commands(&self) -> Result<Commands, BackendError> {
        self.queue
            .commandBuffer()
            .ok_or_else(|| lacking("command buffer"))
    }

    /// Zero-initialized buffer shared by the CPU and GPU.
    fn buffer(&self, length: usize) -> Result<Object<dyn MTLBuffer>, BackendError> {
        self.device
            .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
            .ok_or_else(|| lacking("memory left"))
    }

    /// Copies from staging offset zero to destination row `top` in queue order.
    /// The staging buffer cannot be overwritten until the returned commands finish.
    fn upload(
        &self,
        onto: &ProtocolObject<dyn MTLTexture>,
        page: usize,
        top: usize,
        height: usize,
        stride: usize,
        buffer: &ProtocolObject<dyn MTLBuffer>,
    ) -> Result<Commands, BackendError> {
        let commands = self.commands()?;
        let blit = commands
            .blitCommandEncoder()
            .ok_or_else(|| lacking("encoder"))?;
        unsafe {
            blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                buffer, 0, stride, stride * height, size(onto.width(), height),
                onto, page, 0, origin(0, top),
            );
        }
        blit.endEncoding();
        commands.commit();
        Ok(commands)
    }

    /// Appends recording data to the submission buffer and returns each part's byte offset.
    fn stream(&mut self, parts: [&[u8]; 3]) -> Result<[usize; 3], BackendError> {
        let total: usize = parts.iter().map(|part| part.len()).sum();
        let used = self.streams[self.current].used;
        let room = self.streams[self.current]
            .buffer
            .as_ref()
            .map_or(0, |buffer| buffer.length());
        if room < used + total {
            // A pass never spans buffers. Earlier passes keep their original offsets.
            let larger = self.buffer((used + total).next_power_of_two().max(1 << 16))?;
            let stream = &mut self.streams[self.current];
            (stream.buffer, stream.used) = (Some(larger), 0);
        }
        let stream = &mut self.streams[self.current];
        Ok(parts.map(|part| {
            let start = stream.used;
            if let Some(buffer) = &stream.buffer {
                copy(part, buffer, start);
            }
            stream.used += part.len();
            start
        }))
    }

    fn draw(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        batch: &Batch,
        last: Option<&Batch>,
        canvas: [f32; 4],
        [instances, params, vertices]: [usize; 3],
    ) {
        let used = batch
            .texture
            .and_then(|used| self.textures[used.slot as usize].as_ref());
        let (page, filter) = used.map_or((&self.nothing, Filter::Nearest), |slot| {
            (&slot.texture, slot.desc.filter)
        });
        let sampler = match filter {
            Filter::Nearest => &self.nearest,
            Filter::Linear => &self.linear,
        };
        let edges = [
            page.width(),
            page.height(),
            self.glyphs.width(),
            self.glyphs.height(),
        ];
        let view = [batch.view, canvas, edges.map(|edge| edge as f32)];
        let first = batch.first as usize;
        let (pipeline, start) = match batch.kind {
            Kind::Instances => (&self.instances, instances + first * size_of::<Instance>()),
            Kind::Effect(effect) => {
                let start = instances + first * size_of::<Instance>();
                (&self.effects[effect as usize], start)
            }
            Kind::Quads => (&self.quads, vertices + first * 4 * size_of::<Vertex>()),
        };
        let [x, y, width, height] = batch.scissor.map(|edge| edge as usize);
        let count = batch.count as usize;
        let buffer = self.streams[self.current].buffer.as_deref();
        let same_texture = last.is_some_and(|last| last.texture == batch.texture);
        unsafe {
            if last.is_none_or(|last| last.scissor != batch.scissor) {
                encoder.setScissorRect(MTLScissorRect {
                    x,
                    y,
                    width,
                    height,
                });
            }
            if last.is_none_or(|last| last.kind != batch.kind) {
                encoder.setRenderPipelineState(pipeline);
            }
            if last.is_none() {
                encoder.setVertexBuffer_offset_atIndex(buffer, start, 0);
                encoder.setFragmentTexture_atIndex(Some(&self.glyphs), 1);
            } else {
                encoder.setVertexBufferOffset_atIndex(start, 0);
            }
            if !same_texture || last.is_some_and(|last| last.view != batch.view) {
                encoder.setVertexBytes_length_atIndex(
                    NonNull::from(&view).cast(),
                    size_of_val(&view),
                    1,
                );
            }
            if !same_texture {
                encoder.setFragmentTexture_atIndex(Some(page), 0);
                encoder.setFragmentSamplerState_atIndex(Some(sampler), 0);
            }
            if last.is_none_or(|last| last.palette != batch.palette) {
                let palette = batch
                    .palette
                    .and_then(|used| self.textures[used.slot as usize].as_ref())
                    .map_or(&self.nothing, |slot| &slot.texture);
                encoder.setFragmentTexture_atIndex(Some(palette), 2);
            }
            if let Kind::Effect(_) = batch.kind {
                let start = params + batch.params as usize * size_of::<[f32; 4]>();
                encoder.setVertexBuffer_offset_atIndex(buffer, start, 2);
            }
            match batch.kind {
                Kind::Quads => encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    count * 6,
                ),
                _ => encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    count,
                ),
            }
        }
    }

    /// Clears `onto` and paints the batches of `recording`, whose data begins at `starts`.
    fn pass(
        &self,
        commands: &Commands,
        onto: &ProtocolObject<dyn MTLTexture>,
        recording: &Recording,
        starts: [usize; 3],
    ) -> Result<(), BackendError> {
        let pass = MTLRenderPassDescriptor::new();
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        let [red, green, blue, alpha] = recording.clear.map(f64::from);
        color.setTexture(Some(onto));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        color.setClearColor(MTLClearColor {
            red,
            green,
            blue,
            alpha,
        });
        let encoder = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .ok_or_else(|| lacking("encoder"))?;
        let [width, height] = recording.size.map(|edge| 2.0 / edge as f32);
        let mut last: Option<Batch> = None;
        for batch in &recording.batches {
            // Batches that never sample a picture can leave the previous texture bound.
            let texture = batch.texture.or(last.and_then(|last| last.texture));
            let batch = Batch { texture, ..*batch };
            self.draw(
                &encoder,
                &batch,
                last.as_ref(),
                [width, -height, -1.0, 1.0],
                starts,
            );
            last = Some(batch);
        }
        encoder.endEncoding();
        Ok(())
    }
}

impl Backend for Metal {
    fn max_texture_size(&self) -> u32 {
        let modern = [MTLGPUFamily::Apple3, MTLGPUFamily::Mac2];
        if modern
            .iter()
            .any(|&family| self.device.supportsFamily(family))
        {
            16_384
        } else {
            8_192
        }
    }

    fn create_pictures(
        &mut self,
        slot: TextureSlot,
        desc: TextureDesc,
        stride: u32,
        pages: &[Vec<u8>],
    ) -> Result<(), BackendError> {
        autoreleasepool(|_| {
            let (height, stride) = (desc.height as usize, stride as usize * 4);
            let texture = texture(&self.device, desc, MTLTextureUsage::ShaderRead)?;
            for page in 0..desc.layers as usize {
                let texels = pages.get(page).map_or(&[][..], Vec::as_slice);
                let texels = &texels[..texels.len().min(stride * height)];
                let buffer = self.buffer(stride * height)?;
                copy(texels, &buffer, 0);
                self.upload(&texture, page, 0, height, stride, &buffer)?;
            }
            self.put(slot, texture, desc);
            Ok(())
        })
    }

    fn update_rows(
        &mut self,
        slot: TextureSlot,
        top: u32,
        pixels: &[u8],
    ) -> Result<(), BackendError> {
        autoreleasepool(|_| {
            let existing = self.textures[slot as usize].as_mut().expect("a live slot");
            let texture = existing.texture.clone();
            let stride = existing.desc.width as usize * 4;
            let whole = stride * existing.desc.height as usize;
            let buffer = match existing.upload.take() {
                Some((buffer, previous)) => {
                    previous.waitUntilCompleted();
                    buffer
                }
                None => self.buffer(whole)?,
            };
            copy(pixels, &buffer, 0);
            let rows = pixels.len() / stride;
            let commands = self.upload(&texture, 0, top as usize, rows, stride, &buffer)?;
            self.textures[slot as usize].as_mut().unwrap().upload = Some((buffer, commands));
            Ok(())
        })
    }

    fn create_target(&mut self, slot: TextureSlot, desc: TextureDesc) -> Result<(), BackendError> {
        autoreleasepool(|_| {
            let usage = MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget;
            let texture = texture(&self.device, desc, usage)?;
            let commands = self.commands()?;
            self.pass(&commands, &texture, &Recording::default(), [0; 3])?;
            commands.commit();
            self.put(slot, texture, desc);
            Ok(())
        })
    }

    fn destroy_texture(&mut self, slot: TextureSlot) {
        self.textures[slot as usize] = None;
    }

    fn create_effect(&mut self, name: &str, source: &str) -> Result<(), BackendError> {
        autoreleasepool(|_| {
            let parts = [
                PRELUDE,
                SAMPLING,
                PIXEL,
                EFFECT_BEFORE,
                source,
                EFFECT_AFTER,
            ];
            let effect =
                library(&self.device, &parts.concat()).map_err(|log| shader_error(name, &log))?;
            let pipeline = pipeline(&self.device, &self.library, "oxi_vertex_effect", &effect)?;
            self.effects.push(pipeline);
            Ok(())
        })
    }

    fn upload_glyphs(&mut self, page: GlyphPage<'_>) -> Result<(), BackendError> {
        autoreleasepool(|_| {
            if page.new {
                self.glyphs = glyph_texture(&self.device, page.size)?;
            }
            // Pack rectangles in blit order with no row padding: each coverage texel is one byte.
            let mut texels = Vec::new();
            for part in page.parts {
                let [x, y, width, height] = part.map(|edge| edge as usize);
                let rows = page.pixels.chunks_exact(page.size as usize);
                for row in rows.skip(y).take(height) {
                    texels.extend_from_slice(&row[x..x + width]);
                }
            }
            let buffer = self.buffer(texels.len())?;
            copy(&texels, &buffer, 0);
            let commands = self.commands()?;
            let blit = commands
                .blitCommandEncoder()
                .ok_or_else(|| lacking("encoder"))?;
            let mut start = 0;
            for part in page.parts {
                let [x, y, width, height] = part.map(|edge| edge as usize);
                unsafe {
                    blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                        &buffer, start, width, width * height, size(width, height),
                        &self.glyphs, 0, 0, origin(x, y),
                    );
                }
                start += width * height;
            }
            blit.endEncoding();
            commands.commit();
            Ok(())
        })
    }

    fn begin(&mut self) {
        autoreleasepool(|_| {
            self.current = (self.current + 1) % AHEAD;
            let commands = self.queue.commandBuffer();
            let stream = &mut self.streams[self.current];
            if let Some(earlier) = std::mem::replace(&mut stream.commands, commands) {
                earlier.waitUntilCompleted();
            }
            stream.used = 0;
        });
    }

    fn paint(
        &mut self,
        attachment: Attachment,
        recording: &Recording,
    ) -> Result<bool, BackendError> {
        autoreleasepool(|_| {
            let onto = match attachment {
                Attachment::Window => {
                    let Some(layer) = &self.layer else {
                        return Ok(false);
                    };
                    let [width, height] = recording.size.map(f64::from);
                    let size = CGSize { width, height };
                    if layer.drawableSize() != size {
                        layer.setDrawableSize(size);
                    }
                    let Some(drawable) = layer.nextDrawable() else {
                        return Ok(false);
                    };
                    let texture = drawable.texture();
                    self.drawable = Some(drawable);
                    texture
                }
                Attachment::Texture(slot) => match &self.textures[slot as usize] {
                    Some(slot) => slot.texture.clone(),
                    None => return Ok(false),
                },
            };
            let starts = self.stream([
                bytes_of(&recording.instances),
                bytes_of(&recording.params),
                bytes_of(&recording.vertices),
            ])?;
            let commands = self.streams[self.current].commands.as_ref();
            let commands = commands.ok_or_else(|| lacking("command buffer"))?;
            self.pass(commands, &onto, recording, starts)?;
            Ok(true)
        })
    }

    fn end(&mut self) {
        autoreleasepool(|_| {
            let drawable = self.drawable.take();
            let Some(commands) = &self.streams[self.current].commands else {
                return;
            };
            let in_step = self
                .layer
                .as_ref()
                .is_some_and(|l| l.presentsWithTransaction());
            match drawable {
                // Present in the same transaction as the window resize.
                Some(drawable) if in_step => {
                    commands.commit();
                    commands.waitUntilScheduled();
                    drawable.present();
                }
                Some(drawable) => {
                    commands.presentDrawable(ProtocolObject::from_ref(&*drawable));
                    commands.commit();
                }
                None => commands.commit(),
            }
        });
    }

    #[cfg(any(feature = "testkit", target_os = "macos"))]
    fn finish(&mut self) {
        if let Some(commands) = &self.streams[self.current].commands {
            commands.waitUntilCompleted();
        }
    }

    fn read_target(&mut self, slot: TextureSlot) -> Result<Vec<u8>, BackendError> {
        autoreleasepool(|_| {
            let from = self.textures[slot as usize].as_ref();
            let from = &from.ok_or_else(|| lacking("picture to read"))?.texture;
            let (width, height) = (from.width(), from.height());
            let (row, total) = (width * 4, width * height * 4);
            let buffer = self.buffer(total)?;
            let commands = self.commands()?;
            let blit = commands
                .blitCommandEncoder()
                .ok_or_else(|| lacking("encoder"))?;
            let mut pixels = vec![0; total];
            // SAFETY: Both allocations hold the full target. Wait for the blit to finish
            // before reading the shared buffer into the separate CPU allocation.
            unsafe {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                    from, 0, 0, origin(0, 0), size(width, height), &buffer, 0, row, total,
                );
                blit.endEncoding();
                commands.commit();
                commands.waitUntilCompleted();
                if let Some(error) = commands.error() {
                    return Err(BackendError(error.localizedDescription().to_string()));
                }
                let texels = buffer.contents().cast::<u8>().as_ptr();
                ptr::copy_nonoverlapping(texels, pixels.as_mut_ptr(), total);
            }
            // Targets match the window's BGRA format; readback promises premultiplied RGBA.
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Ok(pixels)
        })
    }
}

fn copy(bytes: &[u8], buffer: &ProtocolObject<dyn MTLBuffer>, start: usize) {
    assert!(start + bytes.len() <= buffer.length());
    let onto = buffer.contents().cast::<u8>();
    // SAFETY: The checked range is in shared storage separate from `bytes`. No in-flight
    // submission uses this range, and the GPU reads it only after commit.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), onto.as_ptr().add(start), bytes.len()) };
}

fn texture(
    device: &ProtocolObject<dyn MTLDevice>,
    desc: TextureDesc,
    usage: MTLTextureUsage,
) -> Result<Texture, BackendError> {
    let wanted = MTLTextureDescriptor::new();
    wanted.setTextureType(MTLTextureType::Type2DArray);
    wanted.setPixelFormat(if usage.contains(MTLTextureUsage::RenderTarget) {
        MTLPixelFormat::BGRA8Unorm
    } else {
        MTLPixelFormat::RGBA8Unorm
    });
    unsafe {
        wanted.setWidth(desc.width as NSUInteger);
        wanted.setHeight(desc.height as NSUInteger);
        wanted.setArrayLength(desc.layers as NSUInteger);
    }
    allocate(device, &wanted, usage)
}

fn glyph_texture(
    device: &ProtocolObject<dyn MTLDevice>,
    edge: u32,
) -> Result<Texture, BackendError> {
    let wanted = MTLTextureDescriptor::new();
    wanted.setTextureType(MTLTextureType::Type2DArray);
    wanted.setPixelFormat(MTLPixelFormat::R8Unorm);
    unsafe {
        wanted.setWidth(edge as NSUInteger);
        wanted.setHeight(edge as NSUInteger);
    }
    allocate(device, &wanted, MTLTextureUsage::ShaderRead)
}

fn allocate(
    device: &ProtocolObject<dyn MTLDevice>,
    wanted: &MTLTextureDescriptor,
    usage: MTLTextureUsage,
) -> Result<Texture, BackendError> {
    wanted.setUsage(usage);
    wanted.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(wanted)
        .ok_or_else(|| lacking("memory left for a picture"))
}

fn sampler(
    device: &ProtocolObject<dyn MTLDevice>,
    filter: MTLSamplerMinMagFilter,
) -> Result<Object<dyn MTLSamplerState>, BackendError> {
    // New descriptors clamp to the edge.
    let wanted = MTLSamplerDescriptor::new();
    wanted.setMinFilter(filter);
    wanted.setMagFilter(filter);
    device
        .newSamplerStateWithDescriptor(&wanted)
        .ok_or_else(|| lacking("sampler"))
}

/// Compiles shaders. Fails with the compiler's log.
fn library(
    device: &ProtocolObject<dyn MTLDevice>,
    source: &str,
) -> Result<Object<dyn MTLLibrary>, String> {
    device
        .newLibraryWithSource_options_error(&NSString::from_str(source), None)
        .map_err(|error| error.localizedDescription().to_string())
}

/// Pairs a vertex function with the fragment function of the same or another library.
fn pipeline(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    vertex: &str,
    fragment: &ProtocolObject<dyn MTLLibrary>,
) -> Result<Object<dyn MTLRenderPipelineState>, BackendError> {
    let function = |library: &ProtocolObject<dyn MTLLibrary>, name: &str| {
        library.newFunctionWithName(&NSString::from_str(name))
    };
    let wanted = MTLRenderPipelineDescriptor::new();
    wanted.setVertexFunction(function(library, vertex).as_deref());
    wanted.setFragmentFunction(function(fragment, "oxi_fragment").as_deref());
    let color = unsafe { wanted.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    color.setBlendingEnabled(true);
    color.setSourceRGBBlendFactor(MTLBlendFactor::One);
    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    device
        .newRenderPipelineStateWithDescriptor_error(&wanted)
        .map_err(|error| BackendError(error.localizedDescription().to_string()))
}

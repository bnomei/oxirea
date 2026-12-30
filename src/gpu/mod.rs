//! The contract between recorded frames and a graphics API.
//!
//! A backend owns GPU textures and paints complete [`Recording`]s. [`Graphics`](crate::Graphics)
//! guarantees live slots, in-bounds ranges and scissor rectangles inside the attachment.
//!
//! Attachments and textures both have their origin at the top left. Any flip an API needs stays
//! inside its backend.

#[cfg(feature = "testkit")]
pub(crate) mod blind;
#[cfg(target_os = "linux")]
pub(crate) mod egl;
#[cfg(any(
    target_os = "linux",
    all(target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) mod gl;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod metal;

use crate::scene::Edition;

/// Shader functions written in the common subset of GLSL and Metal.
pub(crate) const SHARED_SHADER: &str = include_str!("shared.glsl");
pub(crate) const SAMPLING: &str = include_str!("palette.glsl");

/// One sprite, glyph or shape. The vertex shader turns it into four corners.
#[derive(Copy, Clone, Debug, PartialEq)]
#[repr(C)]
pub(crate) struct Instance {
    /// Center in scene units.
    pub center: [f32; 2],
    /// Half the size in scene units. Negative values mirror a picture.
    pub half: [f32; 2],
    /// Texel rectangle of a picture, or the packed outline of a shape.
    pub data: [u16; 4],
    /// Clockwise turn in radians.
    pub angle: f32,
    /// Straight-alpha color.
    pub color: [u8; 4],
    /// Packed kind, flags and extra data. See [`paint`].
    pub paint: u32,
}

/// One corner of a free quad.
#[derive(Copy, Clone, Debug, PartialEq)]
#[repr(C)]
pub(crate) struct Vertex {
    /// Position in scene units.
    pub at: [f32; 2],
    /// Texel on the page, or the offset from the middle of a stroke.
    pub texel: [f32; 2],
    /// Texel bounds for sampling a picture, or the packed half-width of a stroke.
    pub bounds: [u16; 4],
    /// Straight-alpha color.
    pub color: [u8; 4],
    /// Same layout as [`Instance::paint`].
    pub paint: u32,
}

/// Shader layout of `paint`: kind in bits 0–3, flags in 4–7 and extra data from bit 8.
/// Keep the masks in `shared.glsl` and `palette.glsl` in sync with these values.
pub(crate) mod paint {
    pub(crate) const PICTURE: u32 = 0;
    pub(crate) const GLYPH: u32 = 1;
    pub(crate) const SOLID: u32 = 2;
    pub(crate) const STROKE: u32 = 3;
    pub(crate) const RECT: u32 = 4;
    pub(crate) const ELLIPSE: u32 = 5;
    pub(crate) const POLYGON: u32 = 6;
    pub(crate) const RING: u32 = 7;
    pub(crate) const ARC: u32 = 8;
    /// Hard outer edges, so rectangles that touch show no seam.
    pub(crate) const CRISP: u32 = 1 << 4;
    /// Resolve marked texels from a color table.
    pub(crate) const INDEXED: u32 = 1 << 5;
    /// Interpolate resolved colors, never the palette indices themselves.
    pub(crate) const LINEAR: u32 = 1 << 6;
    /// Shift for a picture's page, a polygon's side count or a stroke vertex's side.
    pub(crate) const EXTRA: u32 = 8;
}

/// Dense texture index. Reused only after [`Backend::destroy_texture`].
pub(crate) type TextureSlot = u32;
/// Dense index of a compiled effect.
pub(crate) type EffectSlot = u32;

/// How to sample a picture between texel centers.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum Filter {
    /// Use the nearest texel to preserve hard pixel edges.
    Nearest,
    /// Interpolate neighboring colors for smooth scaling. Indexed pictures resolve each
    /// texel through the palette before interpolation.
    Linear,
}

/// Shared dimensions and sampling mode for the layers of one texture.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) struct TextureDesc {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub filter: Filter,
}

/// Destination of one render pass. A texture attachment must be a live target and
/// cannot also be sampled by that pass.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Attachment {
    Window,
    Texture(TextureSlot),
}

/// What a batch draws.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    /// `count` instances from [`Recording::instances`].
    Instances,
    /// Effect instances, each with one entry in [`Recording::params`].
    Effect(EffectSlot),
    /// `count` groups of four corners from [`Recording::vertices`].
    Quads,
}

/// A slot and its content version for comparing recordings, not a snapshot of the pixels.
/// `Graphics` refreshes versions before comparison so cached geometry sees later edits.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) struct TextureUse {
    pub slot: TextureSlot,
    /// Tracks target repaints, picture uploads and palette edits independently of geometry.
    pub version: u64,
}

/// Consecutive items that share GPU state, so one draw call paints them.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Batch {
    pub kind: Kind,
    /// `None` when nothing in the batch shows a picture.
    pub texture: Option<TextureUse>,
    /// Changes independently of the artwork.
    pub palette: Option<TextureUse>,
    /// Pixels `[x, y, width, height]`, never empty.
    pub scissor: [u32; 4],
    /// Scale and offset from scene units to pixels.
    pub view: [f32; 4],
    /// First instance, or first quad.
    pub first: u32,
    pub count: u32,
    /// First entry in [`Recording::params`].
    pub params: u32,
}

/// Cache key for reusing a scene's recorded draw data at the same position in draw order.
/// Equal keys must identify identical geometry, including its length. [`Recording::matches`]
/// uses one recording's offsets to skip the common prefix in both buffers.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub scene: Edition,
    /// Scale and offset from scene units to pixels.
    pub view: [f32; 4],
    /// Edges of the viewport in pixels.
    pub edges: [u32; 4],
    /// Changes when pictures are added or removed, not when a target is repainted.
    pub textures: u32,
    /// Glyph page generation at draw time.
    pub glyphs: u32,
    /// Whether the copy used block bounds, even if every block was visible.
    pub culling: bool,
}

/// Buffer lengths after one scene, used to truncate a recording at a scene boundary.
#[derive(Copy, Clone, Debug)]
struct Draw {
    /// A composite has no scene edition. Its shader parameters can change independently.
    source: Option<Source>,
    instances: usize,
    vertices: usize,
    params: usize,
    batches: usize,
    /// Snapshot before a later scene can extend the last batch in place.
    last: Option<Batch>,
}

/// Everything painted onto one attachment. Equal recordings paint equal pixels.
#[derive(Clone, Debug, Default)]
pub(crate) struct Recording {
    /// Attachment size in pixels.
    pub size: [u32; 2],
    /// Premultiplied clear color.
    pub clear: [f32; 4],
    /// Effect already included in the retained pixels. Compare parameters by bit pattern.
    pub baked: Option<(crate::Effect, [u32; 4])>,
    /// Glyph page generation. Reassigning texels invalidates earlier recordings.
    pub glyphs: u32,
    pub instances: Vec<Instance>,
    pub vertices: Vec<Vertex>,
    pub params: Vec<[f32; 4]>,
    pub batches: Vec<Batch>,
    draws: Vec<Draw>,
    /// Number of consecutive draws confirmed for this frame, including newly recorded draws.
    kept: usize,
}

impl Recording {
    /// Starts a frame without clearing the previous draws. Only a matching prefix is reusable.
    pub(crate) fn restart(&mut self, size: [u32; 2], clear: [f32; 4]) {
        (self.size, self.clear, self.kept) = (size, clear, 0);
        self.baked = None;
    }

    /// Advances past the next cached draw only if its source matches.
    pub(crate) fn keep(&mut self, source: &Source) -> bool {
        let next = self.draws.get(self.kept);
        let same = next.is_some_and(|draw| draw.source.as_ref() == Some(source));
        self.kept += usize::from(same);
        same
    }

    /// Reuses the camera quad for an unchanged viewport. Submission must still
    /// bind the current image, palette and shader parameters.
    pub(crate) fn keep_composite(&mut self, scissor: [u32; 4]) -> Option<usize> {
        let draw = self
            .draws
            .get(self.kept)
            .filter(|draw| draw.source.is_none())?;
        let batch = draw.batches.checked_sub(1)?;
        if self.batches[batch].scissor != scissor {
            return None;
        }
        self.kept += 1;
        Some(batch)
    }

    /// Checks for this scene edition regardless of camera.
    pub(crate) fn has(&self, scene: Edition) -> bool {
        self.draws
            .iter()
            .any(|draw| draw.source.is_some_and(|s| s.scene == scene))
    }

    /// Discards unconfirmed draws and restores the last retained batch to its original length.
    pub(crate) fn cut(&mut self) {
        self.draws.truncate(self.kept);
        let end = self.draws.last();
        self.instances.truncate(end.map_or(0, |end| end.instances));
        self.vertices.truncate(end.map_or(0, |end| end.vertices));
        self.params.truncate(end.map_or(0, |end| end.params));
        self.batches.truncate(end.map_or(0, |end| end.batches));
        if let (Some(batch), Some(last)) = (self.batches.last_mut(), end.and_then(|end| end.last)) {
            *batch = last;
        }
    }

    /// Saves the buffer lengths and final batch needed to truncate a later frame here.
    pub(crate) fn sign(&mut self, source: Option<Source>) {
        self.draws.push(Draw {
            source,
            instances: self.instances.len(),
            vertices: self.vertices.len(),
            params: self.params.len(),
            batches: self.batches.len(),
            last: self.batches.last().copied(),
        });
        self.kept = self.draws.len();
    }

    /// Skips geometry and sprite parameters for the matching scene prefix.
    /// Composite parameters are bound at submission and must still match bitwise.
    /// Batches track independent changes to viewports, textures and palettes.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        let (mut instances, mut vertices, mut params) = (0, 0, 0);
        let both = self.draws.iter().zip(&other.draws);
        for (draw, _) in both.take_while(|(draw, other)| draw.source == other.source) {
            let bound = params..draw.params;
            if draw.source.is_none() && !same(&self.params[bound.clone()], &other.params[bound]) {
                return false;
            }
            (instances, vertices, params) = (draw.instances, draw.vertices, draw.params);
        }
        self.size == other.size
            && self.clear == other.clear
            && self.baked == other.baked
            && self.glyphs == other.glyphs
            && self.batches == other.batches
            && same(&self.instances[instances..], &other.instances[instances..])
            && same(&self.vertices[vertices..], &other.vertices[vertices..])
            && same(&self.params[params..], &other.params[params..])
    }
}

/// Check the last 4 KiB first: moving objects often draw after static backgrounds.
fn same<T: Plain>(some: &[T], others: &[T]) -> bool {
    let (some, others) = (bytes_of(some), bytes_of(others));
    if some.len() != others.len() || some.is_empty() {
        // Avoid the AVX-512 comparison overhead for empty slices.
        return some.len() == others.len();
    }
    let rest = some.len().saturating_sub(4096);
    some[rest..] == others[rest..] && some[..rest] == others[..rest]
}

/// Plain data without padding, safe to hand to a GPU byte by byte.
///
/// # Safety
///
/// Every byte of the type must always be initialized.
#[allow(unsafe_code)]
pub(crate) unsafe trait Plain: Copy {}

const _: () = assert!(size_of::<Instance>() == 36 && size_of::<Vertex>() == 32);

// SAFETY: The assertion above rules out padding: the fields alone add up to these sizes.
#[allow(unsafe_code)]
unsafe impl Plain for Instance {}
// SAFETY: As above.
#[allow(unsafe_code)]
unsafe impl Plain for Vertex {}
// SAFETY: Four floats leave no padding.
#[allow(unsafe_code)]
unsafe impl Plain for [f32; 4] {}

/// Borrows the initialized bytes of `items` without copying.
#[allow(unsafe_code)]
pub(crate) fn bytes_of<T: Plain>(items: &[T]) -> &[u8] {
    // SAFETY: `Plain` promises initialized bytes, and the length covers exactly the slice.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), size_of_val(items)) }
}

/// A failed native graphics call, described for a log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BackendError(pub String);

/// Row-major glyph coverage, one byte per texel.
pub(crate) struct GlyphPage<'a> {
    /// Edge of the square page.
    pub size: u32,
    pub pixels: &'a [u8],
    /// Nonempty, in-bounds areas `[left, top, width, height]` filled since the last upload.
    pub parts: &'a [[u32; 4]],
    /// Replace the GPU page before uploading. Only regions uploaded since replacement are sampled.
    pub new: bool,
}

/// Paints recordings with one graphics API.
///
/// `Graphics` calls `begin` only for the first pass that needs painting and pairs it with
/// `end` even if a pass fails. Later passes may sample earlier targets in the same submission.
/// `end` need not wait for the GPU, so the backend must keep submitted resources alive.
pub(crate) trait Backend {
    /// Longest texture edge in pixels.
    fn max_texture_size(&self) -> u32;

    /// Uploads RGBA8 pages (premultiplied colors, indices or palette data) into a free slot.
    /// Each page contains whole rows of `stride` pixels, at least `desc.width` per row.
    /// Atlas pages can end early; only uploaded rows may be sampled.
    fn create_pictures(
        &mut self,
        slot: TextureSlot,
        desc: TextureDesc,
        stride: u32,
        pages: &[Vec<u8>],
    ) -> Result<(), BackendError>;

    /// Updates an existing single-page texture in submission order. `pixels`
    /// contains tightly packed, full-width RGBA8 rows starting at `top`.
    /// The allocation and all rows outside the update remain unchanged.
    fn update_rows(
        &mut self,
        slot: TextureSlot,
        top: u32,
        pixels: &[u8],
    ) -> Result<(), BackendError>;

    /// Creates a transparent picture that can also be painted onto.
    fn create_target(&mut self, slot: TextureSlot, desc: TextureDesc) -> Result<(), BackendError>;

    /// Frees a texture. Submitted frames that still use it stay valid.
    fn destroy_texture(&mut self, slot: TextureSlot);

    /// Compiles an effect into the next slot.
    fn create_effect(&mut self, name: &str, source: &str) -> Result<(), BackendError>;

    /// Uploads changed regions. Incremental uploads never overwrite glyphs used by earlier frames.
    fn upload_glyphs(&mut self, page: GlyphPage<'_>) -> Result<(), BackendError>;

    /// Starts a submission. Waits when the GPU is too far behind.
    fn begin(&mut self);

    /// Paints one attachment. Returns `false` when the system has no surface for it right now.
    fn paint(
        &mut self,
        attachment: Attachment,
        recording: &Recording,
    ) -> Result<bool, BackendError>;

    /// Submits all passes and presents the window if it was painted.
    fn end(&mut self);

    /// Waits for the last rendering submission to complete.
    #[cfg(any(feature = "testkit", target_os = "macos"))]
    fn finish(&mut self);

    /// Waits for submitted work and copies a target's premultiplied RGBA bytes, top row first.
    fn read_target(&mut self, slot: TextureSlot) -> Result<Vec<u8>, BackendError>;
}

/// Keeps lines containing `error`, falling back to the full log for other driver formats.
pub(crate) fn shader_error(name: &str, log: &str) -> BackendError {
    let mut lines = log.lines().filter(|line| line.contains("error"));
    let detail = match lines.next() {
        Some(first) => lines.fold(first.to_owned(), |all, line| format!("{all}\n{line}")),
        None => log.trim_end_matches('\0').trim().to_owned(),
    };
    BackendError(format!("effect {name}: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_errors_keep_the_lines_that_matter_or_everything() {
        let log = "0:2: warning: unused\n0:3: error: no `x`\nnote\n0:4: error: no `y`\n";
        let short = shader_error("lamp", log);
        assert_eq!(
            short.0,
            "effect lamp: 0:3: error: no `x`\n0:4: error: no `y`"
        );
        // Other drivers word it differently, and end the log with a zero.
        let whole = shader_error("lamp", " Link failed: `ghost` has no source\n\0");
        assert_eq!(whole.0, "effect lamp: Link failed: `ghost` has no source");
    }
}

//! Manages graphics resources and batches scene commands for the window and offscreen targets.
//!
//! Each attachment alternates between two recordings. The renderer reuses geometry from
//! the matching prefix of the older recording. At frame end it compares the result with
//! the recording on display to decide whether the attachment needs repainting.

pub(crate) mod palette;

use crate::atlas::TextureId;
use crate::font::{raster_size, Glyphs};
use crate::gpu::{
    paint, Attachment, Backend, BackendError, Batch, Filter, Instance, Kind, Recording, Source,
    TextureDesc, TextureSlot, TextureUse,
};
use crate::scene::{Run, RunKind, Tape, BLOCK};
use crate::{Atlas, AtlasBuilder, Camera, Color, Effect, Image, Rect, Region, Scene};
use glam::{Vec2, Vec4};
use std::fmt;
use std::ops::Range;

/// Owns textures, palettes, render targets and effects for one game or test stage.
///
/// Load resources during startup or through [`Frame::graphics`](crate::Frame::graphics).
/// Copying a handle does not extend a resource's lifetime. Regions from an unloaded atlas
/// or a destroyed target no longer draw.
///
/// [`Canvas::draw`] records commands. At frame end, the renderer processes targets before
/// the window and skips valid surfaces with matching recordings. Capturing pixels can force
/// pending work to complete earlier.
pub struct Graphics {
    backend: Box<dyn Backend>,
    textures: Vec<Texture>,
    /// Invalidates cached scene bindings when a game-visible texture is added or removed.
    changes: u32,
    /// Slots freed this frame but still available to pending draws.
    doomed: Vec<TextureSlot>,
    /// Unshaded camera inputs shared by size until frame end. All slots are in `doomed`.
    scratch: Vec<([u32; 2], TextureSlot)>,
    /// Name and source of every compiled effect.
    effects: Vec<(String, String)>,
    glyphs: Glyphs,
    window: Surface,
    screen_pass: Option<Box<palette::ScreenPass>>,
    palette_effect: Option<Effect>,
    grids: Vec<palette::Grid>,
    /// Where the window's contents go: the window itself, or a texture on a test stage.
    onto: Attachment,
    /// Window size in pixels.
    size: [u32; 2],
    /// Pixels per point.
    scale: f32,
    /// Targets drawn in this frame, in the order they are painted.
    queue: Vec<TextureSlot>,
    /// Whether the system had no surface for the window in this frame.
    missed: bool,
    /// Packed sort keys for runs in draw order.
    sorted: Vec<u64>,
    /// Scratch buffer for radix sort.
    spare: Vec<u64>,
}

/// A retired slot loses its ID immediately but stays allocated until frame end.
struct Texture {
    id: Option<TextureId>,
    /// Changes on target repaints, picture uploads and palette edits. Each new
    /// resource starts in its own range so reusing a slot invalidates old draws.
    version: u64,
    /// Present on targets.
    surface: Option<Box<Surface>>,
    /// Present on color tables, which use the same upload and lifetime rules as images.
    palette: Option<Box<palette::Table>>,
    /// Kept for resizing a target.
    filter: Filter,
}

impl Texture {
    fn new(id: TextureId, target: Option<Filter>) -> Self {
        Self {
            id: Some(id),
            version: id.first_version(),
            surface: target.map(|_| Box::default()),
            palette: None,
            filter: target.unwrap_or(Filter::Nearest),
        }
    }

    const FREE: Self = Self {
        id: None,
        version: 0,
        surface: None,
        palette: None,
        filter: Filter::Nearest,
    };
}

/// Pending and last presented recordings for one window or render target.
#[derive(Default)]
struct Surface {
    next: Recording,
    shown: Recording,
    /// Processed views are reused by position, even when the camera moves.
    layers: Vec<Layer>,
    used: usize,
    /// Whether `next` was recorded in this frame.
    recorded: bool,
    /// Whether the attachment still shows `shown`.
    valid: bool,
}

/// One run of identical processed cameras. The parent reserves its position in
/// draw order while the layer records in viewport-local physical pixels.
struct Layer {
    camera: Camera,
    /// The draw that composites this view into the parent recording.
    batch: usize,
    next: Recording,
    scene: Option<Target>,
    /// Needed only when a palette consumes a custom shader's output.
    shaded: Option<Target>,
}

impl Surface {
    fn restart(&mut self, size: [u32; 2], clear: Color) {
        self.next.restart(size, clear.premultiplied());
        self.used = 0;
    }

    fn layer(
        &mut self,
        camera: Camera,
        lens: &mut Lens,
        consecutive: bool,
        cache: bool,
    ) -> &mut Recording {
        let [x, y, w, h] = lens.scissor(None).unwrap();
        lens.offset -= Vec2::new(x as f32, y as f32);
        lens.edges = [0, 0, w, h];
        if !consecutive || self.layers[self.used - 1].camera != camera {
            let batch = self.next.keep_composite([x, y, w, h]).unwrap_or_else(|| {
                let batch = self.next.composite([x, y, w, h]);
                self.next.sign(None);
                batch
            });
            if self.used == self.layers.len() {
                self.layers.push(Layer {
                    camera,
                    batch,
                    next: Recording::default(),
                    scene: None,
                    shaded: None,
                });
            }
            let layer = &mut self.layers[self.used];
            layer.camera = camera;
            layer.batch = batch;
            layer.next.restart([w, h], [0.; 4]);
            if cache && camera.palette.is_none() {
                layer.next.baked = camera
                    .effect
                    .map(|(fx, params)| (fx, params.map(f32::to_bits)));
            }
            self.used += 1;
        } else if !cache {
            // Consecutive draws share one effect. A normal draw opts the whole layer out.
            self.layers[self.used - 1].next.baked = None;
        }
        &mut self.layers[self.used - 1].next
    }
}

impl Recording {
    /// Reserve a 1:1 picture in draw order. Bind the source only at submission,
    /// once earlier targets are current and the layer's physical size is final.
    fn composite(&mut self, scissor: [u32; 4]) -> usize {
        self.cut();
        let [x, y, w, h] = scissor;
        let half = [w as f32 * 0.5, h as f32 * 0.5];
        let index = self.batches.len();
        self.batches.push(Batch {
            kind: Kind::Instances,
            texture: None,
            palette: None,
            scissor,
            view: [1., 1., x as f32, y as f32],
            first: self.instances.len() as u32,
            count: 0,
            params: self.params.len() as u32,
        });
        self.instances.push(Instance {
            center: half,
            half,
            data: [0, 0, w as u16, h as u16],
            angle: 0.,
            color: [255; 4],
            paint: paint::PICTURE,
        });
        self.params.push([0.; 4]);
        index
    }

    fn bind(
        &mut self,
        index: usize,
        input: TextureUse,
        effect: Option<(Effect, [f32; 4])>,
        palette: Option<TextureUse>,
    ) {
        let batch = &mut self.batches[index];
        batch.count = 1;
        batch.texture = Some(input);
        batch.palette = palette;
        let (kind, params) = effect.map_or((Kind::Instances, [0.; 4]), |(effect, params)| {
            (Kind::Effect(effect.0), params)
        });
        batch.kind = kind;
        self.params[batch.params as usize] = params;
    }
}

/// An offscreen picture that scenes can be drawn onto. A plain copyable value.
///
/// Use one to paint an expensive backdrop once, to draw a pixel art world at its own resolution,
/// or to run an effect over a whole scene. It costs four bytes of memory per pixel until
/// [`Graphics::destroy_target`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Target {
    id: TextureId,
    size: [u16; 2],
}

impl Target {
    /// The whole picture, to draw as a sprite.
    pub fn region(self) -> Region {
        Region {
            texture: self.id,
            original: None,
            page: 0,
            area: [0, 0, self.size[0], self.size[1]],
        }
    }
}

/// A fixed-size, writable RGBA picture. Its region stays valid across uploads.
/// Free the GPU storage with [`Graphics::destroy_dynamic_texture`].
///
/// # Examples
///
/// Record a two-pixel status light once. Update its pixels before drawing the
/// same scene again. Each update replaces the entire image in top-to-bottom row
/// order with four bytes per pixel. Supply straight alpha, even for dim pixels.
///
/// ```
/// use oxirea::{prelude::*, DynamicTexture};
///
/// fn lights(g: &mut Graphics) -> Result<(Scene, DynamicTexture), GraphicsError> {
///     let mut texture = g.create_dynamic_texture(2, 1, Filter::Nearest)?;
///     let mut scene = Scene::new();
///     scene.sprite((20., 10.), Sprite::new(texture.region()).with_size((40., 20.)));
///     let red_and_half_green = [255, 0, 0, 255, 0, 255, 0, 128];
///     g.update_dynamic_texture(&mut texture, &red_and_half_green)?;
///     Ok((scene, texture))
/// }
/// # #[cfg(feature = "testkit")]
/// # lights(oxirea::testkit::Stage::blind(40., 20.).graphics()).unwrap();
/// ```
///
/// For packed one-bit rows, [`FramePresenter`](crate::monochrome::FramePresenter)
/// handles expansion, scaling and skipping unchanged rows.
pub struct DynamicTexture {
    region: Region,
    desc: TextureDesc,
    /// Reused for straight-to-premultiplied RGBA conversion.
    pixels: Vec<u8>,
}

impl DynamicTexture {
    /// The whole picture, usable in a retained scene before or after an update.
    pub fn region(&self) -> Region {
        self.region
    }
}

/// A failed graphics operation.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GraphicsError {
    /// A picture is empty or longer than the GPU allows.
    Size {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
        /// Longest edge the GPU allows.
        limit: u32,
    },
    /// The graphics backend could not compile or link an effect.
    Effect(String),
    /// The target was destroyed, replaced by a resize or created in another context.
    TargetGone,
    /// The writable picture belongs to another graphics context.
    TextureGone,
    /// Invalid colors, slot range, or palette binding.
    Palette(&'static str),
    /// The supplied pixels do not have the required byte length.
    PixelLength {
        /// Required bytes for this picture.
        expected: usize,
        /// Number of bytes supplied.
        actual: usize,
    },
    /// The graphics driver failed.
    Driver(String),
}

impl fmt::Display for GraphicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size {
                width,
                height,
                limit,
            } => write!(
                f,
                "picture of {width}x{height} pixels; edges are 1 to {limit}"
            ),
            Self::Effect(detail) => f.write_str(detail),
            Self::TargetGone => f.write_str("target no longer exists"),
            Self::TextureGone => f.write_str("texture does not belong to this graphics context"),
            Self::Palette(message) => f.write_str(message),
            Self::PixelLength { expected, actual } => {
                write!(f, "expected {expected} pixel bytes, got {actual}")
            }
            Self::Driver(detail) => write!(f, "graphics driver failed: {detail}"),
        }
    }
}

impl std::error::Error for GraphicsError {}

impl From<BackendError> for GraphicsError {
    fn from(error: BackendError) -> Self {
        Self::Driver(error.0)
    }
}

impl fmt::Debug for Graphics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Graphics")
            .field("size", &self.size)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

impl Graphics {
    pub(crate) fn new(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            textures: Vec::new(),
            changes: 0,
            doomed: Vec::new(),
            scratch: Vec::new(),
            effects: Vec::new(),
            glyphs: Glyphs::default(),
            window: Surface::default(),
            screen_pass: None,
            palette_effect: None,
            grids: Vec::new(),
            onto: Attachment::Window,
            size: [1, 1],
            scale: 1.0,
            queue: Vec::new(),
            missed: false,
            sorted: Vec::new(),
            spare: Vec::new(),
        }
    }

    /// Uploads the atlas pages and their original color tables. Previously recorded
    /// regions become drawable in this context. Pass the returned handle to
    /// [`Self::unload`] to free both the pages and the tables.
    ///
    /// # Errors
    ///
    /// Returns an error when a page is too large for the GPU or the driver fails.
    /// A failed upload leaves none of the atlas's regions drawable.
    pub fn load(&mut self, atlas: AtlasBuilder) -> Result<Atlas, GraphicsError> {
        let [width, height] = atlas.extent();
        self.check_size(width, height)?;
        let desc = TextureDesc {
            width,
            height,
            layers: atlas.pages.len().max(1) as u32,
            filter: atlas.filter,
        };
        let pages: Vec<_> = atlas.pages.into_iter().map(|page| page.pixels).collect();
        let slot = self.free_slot();
        self.backend
            .create_pictures(slot, desc, atlas.stride, &pages)?;
        self.put(slot, Texture::new(atlas.id, None));
        for (palette, keys) in atlas.palettes {
            let table = palette::Table::new(keys, Some(atlas.id));
            if let Err(error) = self.load_palette(palette, table) {
                self.unload(Atlas(atlas.id));
                return Err(error);
            }
        }
        Ok(Atlas(atlas.id))
    }

    /// Frees the atlas pages and their original color tables. Its regions stop
    /// drawing. Separately created sprite palettes remain available to other atlases.
    pub fn unload(&mut self, atlas: Atlas) {
        for index in 0..self.textures.len() {
            let texture = &self.textures[index];
            if texture
                .palette
                .as_ref()
                .is_some_and(|table| table.owner == Some(atlas.0))
            {
                if let Some(id) = texture.id {
                    self.free(id);
                }
            }
        }
        self.free(atlas.0);
    }

    /// Allocates a transparent, writable picture with a stable region.
    ///
    /// # Errors
    /// Returns an error for an unsupported size or if allocation fails.
    pub fn create_dynamic_texture(
        &mut self,
        width: u32,
        height: u32,
        filter: Filter,
    ) -> Result<DynamicTexture, GraphicsError> {
        self.check_size(width, height)?;
        let desc = TextureDesc {
            width,
            height,
            layers: 1,
            filter,
        };
        let pixels = vec![0; width as usize * height as usize * 4];
        let id = TextureId::new();
        let slot = self.free_slot();
        self.backend
            .create_pictures(slot, desc, width, std::slice::from_ref(&pixels))?;
        self.put(slot, Texture::new(id, None));
        Ok(DynamicTexture {
            region: Region {
                texture: id,
                original: None,
                page: 0,
                area: [0, 0, width as u16, height as u16],
            },
            desc,
            pixels,
        })
    }

    /// Replaces all texels from tightly packed, top-first straight-alpha RGBA8 bytes.
    /// Retained scenes sampling the picture repaint on their next draw.
    ///
    /// # Errors
    /// Returns an error for the wrong context, wrong byte count, or a driver failure.
    pub fn update_dynamic_texture(
        &mut self,
        texture: &mut DynamicTexture,
        rgba: &[u8],
    ) -> Result<(), GraphicsError> {
        if rgba.len() != texture.pixels.len() {
            return Err(GraphicsError::PixelLength {
                expected: texture.pixels.len(),
                actual: rgba.len(),
            });
        }
        let rows = 0..texture.desc.height as usize;
        self.write_dynamic_texture(texture, rows, |pixels| {
            crate::atlas::premultiply(rgba, pixels);
        })
    }

    /// Exposes only the requested rows of the staging buffer. Retained scenes
    /// see the new texture version after the upload succeeds.
    pub(crate) fn write_dynamic_texture(
        &mut self,
        texture: &mut DynamicTexture,
        rows: Range<usize>,
        write: impl FnOnce(&mut [u8]),
    ) -> Result<(), GraphicsError> {
        let slot = self
            .slot(texture.region.texture)
            .ok_or(GraphicsError::TextureGone)?;
        let stride = texture.desc.width as usize * 4;
        let pixels = &mut texture.pixels[rows.start * stride..rows.end * stride];
        write(pixels);
        self.backend.update_rows(slot, rows.start as u32, pixels)?;
        self.textures[slot as usize].version += 1;
        Ok(())
    }

    /// Frees a writable picture. All copies of its region stop drawing on subsequent
    /// recordings. Call this on the context that created the texture.
    pub fn destroy_dynamic_texture(&mut self, texture: DynamicTexture) {
        self.free(texture.region.texture);
    }

    /// Compiles an effect for [`Sprite::with_effect`](crate::Sprite::with_effect)
    /// or [`Camera::with_effect`]. Use a built-in [`monotron`](crate::monotron) shader
    /// or supply your own. Errors identify the effect by `name`.
    /// Loading the same name and source again returns the first handle. Each distinct
    /// pair stays loaded for this context's lifetime. Animate with `params` rather
    /// than generating new source each frame.
    ///
    /// `source` defines `vec4 effect(vec2 uv)` in the part of GLSL that Metal shares. `uv` runs
    /// from `(0, 0)` at the top left of the picture to `(1, 1)`. The function can read
    /// `picture(uv)`, which clamps samples to the picture's edge, the picture's `size` in
    /// pixels and the four `params` of the sprite or camera. Both `picture` and `effect`
    /// must return premultiplied RGBA. A blind test stage skips shader compilation.
    ///
    /// Write `2.0` for a float, never `2`: only Metal accepts both. Avoid the popular
    /// `fract(sin(x) * 43758.5)` noise, which differs from GPU to GPU.
    ///
    /// # Errors
    ///
    /// Returns [`GraphicsError::Effect`] with the compiler's message.
    pub fn load_effect(&mut self, name: &str, source: &str) -> Result<Effect, GraphicsError> {
        let known = self
            .effects
            .iter()
            .position(|(n, s)| n == name && s == source);
        if let Some(index) = known {
            return Ok(Effect(index as u32));
        }
        self.backend
            .create_effect(name, source)
            .map_err(|error| GraphicsError::Effect(error.0))?;
        self.effects.push((name.to_owned(), source.to_owned()));
        Ok(Effect(self.effects.len() as u32 - 1))
    }

    /// Creates a transparent offscreen picture, in pixels.
    ///
    /// # Errors
    ///
    /// Returns an error for an empty or too large size, or when the driver fails.
    pub fn create_target(
        &mut self,
        width: u32,
        height: u32,
        filter: Filter,
    ) -> Result<Target, GraphicsError> {
        self.check_size(width, height)?;
        let id = TextureId::new();
        let slot = self.free_slot();
        let desc = TextureDesc {
            width,
            height,
            layers: 1,
            filter,
        };
        self.backend.create_target(slot, desc)?;
        self.put(slot, Texture::new(id, Some(filter)));
        Ok(Target {
            id,
            size: [width as u16, height as u16],
        })
    }

    /// Resizes a target in pixels, leaving it unchanged if both dimensions already match.
    ///
    /// A size change replaces the target with a transparent one. Copies of the previous handle
    /// become invalid. Call [`Target::region`] again and update sprites that used the old region.
    ///
    /// # Errors
    ///
    /// A size change fails if this context does not own a live target or cannot allocate
    /// the replacement. The handle stays unchanged. A matching size skips validation.
    pub fn resize_target(
        &mut self,
        target: &mut Target,
        width: u32,
        height: u32,
    ) -> Result<(), GraphicsError> {
        if target.size.map(u32::from) == [width, height] {
            return Ok(());
        }
        let slot = self.slot(target.id).ok_or(GraphicsError::TargetGone)?;
        let filter = self.textures[slot as usize].filter;
        let resized = self.create_target(width, height, filter)?;
        self.free(target.id);
        *target = resized;
        Ok(())
    }

    /// Discards pending writes to this target and invalidates all copies of its handle
    /// and regions. A stale handle has no effect.
    pub fn destroy_target(&mut self, target: Target) {
        self.free(target.id);
    }

    /// Starts a window recording with a clear color and coordinates in points.
    ///
    /// Draw multiple scenes on the returned canvas to layer them. Calling this method again
    /// discards earlier window commands for this frame. Skipping it preserves the previous image.
    pub fn window(&mut self, clear: Color) -> Canvas<'_> {
        let surface = &mut self.window;
        surface.restart(self.size, clear);
        surface.recorded = true;
        let scale = self.scale;
        Canvas {
            graphics: self,
            onto: Some(Attachment::Window),
            scale,
            processing: false,
        }
    }

    /// Starts an offscreen recording with a clear color and coordinates in pixels.
    ///
    /// The renderer processes targets in first-request order before the window. Request a
    /// target before any other target that samples it. A target cannot sample itself.
    ///
    /// Record the target each frame to pick up changes to its inputs. Unchanged recordings
    /// reuse the previous pixels. Calling this again replaces pending draws to the same
    /// target without changing its place in the queue. A stale handle yields a canvas
    /// that ignores draws.
    pub fn target(&mut self, target: Target, clear: Color) -> Canvas<'_> {
        let slot = self.slot(target.id);
        if let Some(slot) = slot {
            let surface = self.surface(Attachment::Texture(slot));
            let size = target.size.map(u32::from);
            surface.restart(size, clear);
            if !std::mem::replace(&mut surface.recorded, true) {
                self.queue.push(slot);
            }
        }
        Canvas {
            graphics: self,
            onto: slot.map(Attachment::Texture),
            scale: 1.0,
            processing: false,
        }
    }

    /// Submits all pending targets in order, then reads `target` as a straight-alpha
    /// [`Image`]. The window stays pending. Readback waits for the GPU, and converting
    /// translucent pixels back from premultiplied bytes can round their RGB values.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target, a blind test stage or a driver failure.
    pub fn capture(&mut self, target: Target) -> Result<Image, GraphicsError> {
        let slot = self.slot(target.id).ok_or(GraphicsError::TargetGone)?;
        self.paint(None)?;
        self.read(slot, target.size.map(u32::from))
    }

    /// Captures this frame's window in physical pixels, including camera effects and the
    /// final screen palette. Before [`Self::window`] the image is transparent, even if a
    /// previous frame is still visible. Like [`Self::capture`], this waits for the GPU
    /// and leaves window commands pending for presentation.
    ///
    /// # Errors
    ///
    /// Returns an error if the temporary target cannot be created, the stage is blind
    /// or the driver fails.
    pub fn capture_window(&mut self) -> Result<Image, GraphicsError> {
        let [width, height] = self.size;
        let copy = self.create_target(width, height, Filter::Nearest)?;
        let slot = self.slot(copy.id).ok_or(GraphicsError::TargetGone)?;
        let window = self.window.recorded.then_some(Attachment::Texture(slot));
        let result = self
            .paint(window)
            .and_then(|_| self.read(slot, [width, height]));
        self.free(copy.id);
        result
    }

    /// Starts a frame for a window of `size` pixels.
    pub(crate) fn begin_frame(&mut self, size: [u32; 2], scale: f32) {
        (self.size, self.scale) = (size.map(|edge| edge.max(1)), scale);
        self.glyphs.begin_frame();
        self.window.recorded = false;
        self.missed = false;
    }

    /// Paints what changed and shows it. Returns whether the window was painted.
    pub(crate) fn end_frame(&mut self) -> Result<bool, GraphicsError> {
        let recorded = std::mem::take(&mut self.window.recorded);
        let painted = self.paint(recorded.then_some(self.onto));
        self.release_unused_grids();
        self.scratch.clear();
        for slot in self.doomed.drain(..) {
            self.backend.destroy_texture(slot);
            self.textures[slot as usize] = Texture::FREE;
        }
        painted
    }

    /// Whether the last frame lacks glyphs or found no surface, so another has to follow.
    pub(crate) fn is_incomplete(&self) -> bool {
        self.glyphs.is_full() || self.missed
    }

    /// Paints the window next time even if nothing changed, because the system lost its picture.
    pub(crate) fn invalidate_window(&mut self) {
        self.window.valid = false;
    }

    /// Waits until the GPU has painted everything handed to it.
    #[cfg(any(feature = "testkit", target_os = "macos"))]
    pub(crate) fn finish(&mut self) {
        self.backend.finish();
    }

    /// Sends the window's contents to an offscreen texture instead of a real window.
    #[cfg(feature = "testkit")]
    pub(crate) fn paint_window_onto(&mut self, target: Target) {
        let slot = self.slot(target.id);
        self.onto = slot.map_or(Attachment::Window, Attachment::Texture);
        self.window.valid = false;
    }

    fn surface(&mut self, onto: Attachment) -> &mut Surface {
        match onto {
            Attachment::Window => &mut self.window,
            Attachment::Texture(slot) => {
                let surface = self.textures[slot as usize].surface.as_deref_mut();
                surface.expect("only targets are drawn onto")
            }
        }
    }

    fn paint(&mut self, window: Option<Attachment>) -> Result<bool, GraphicsError> {
        let changes = self.changes;
        self.glyphs.upload(&mut *self.backend)?;
        let composition = window
            .map(|onto| self.window_attachment(onto))
            .transpose()?;
        let mut begun = false;
        let mut result = Ok(false);
        let mut queue = std::mem::take(&mut self.queue);
        for slot in queue.drain(..) {
            result = self.paint_target(slot, &mut begun).and(result);
        }
        self.queue = queue;
        if let (Some(onto), Some(composition)) = (window, composition) {
            let mut surface = std::mem::take(&mut self.window);
            let painted = self
                .show(composition, &mut surface, &mut begun, onto != self.onto)
                .and_then(|changed| self.resolve_screen(composition, onto, changed, &mut begun));
            self.window = surface;
            result = result.and(painted);
        }
        if begun {
            self.backend.end();
        }
        // Scenes cannot reference the private targets and grids allocated during submission.
        self.changes = changes;
        result
    }

    fn paint_target(
        &mut self,
        slot: TextureSlot,
        begun: &mut bool,
    ) -> Result<TextureUse, GraphicsError> {
        let mut surface = self.textures[slot as usize].surface.take().unwrap();
        surface.recorded = false;
        let painted = self.show(Attachment::Texture(slot), &mut surface, begun, false);
        let texture = &mut self.textures[slot as usize];
        texture.surface = Some(surface);
        texture.version += u64::from(painted?);
        Ok(TextureUse {
            slot,
            version: texture.version,
        })
    }

    /// Paints a surface unless it already shows the same thing.
    fn show(
        &mut self,
        onto: Attachment,
        surface: &mut Surface,
        begun: &mut bool,
        snapshot: bool,
    ) -> Result<bool, GraphicsError> {
        self.refresh(&mut surface.next)?;
        self.release_layers(surface.layers.drain(surface.used..));
        for layer in &mut surface.layers {
            self.paint_layer(layer, &mut surface.next, begun, snapshot)?;
        }
        if !snapshot && surface.valid && surface.next.matches(&surface.shown) {
            // Equal pixels can have newer scene keys. Retain those keys for the next frame.
            std::mem::swap(&mut surface.next, &mut surface.shown);
            return Ok(false);
        }
        if !std::mem::replace(begun, true) {
            self.backend.begin();
        }
        if snapshot {
            // A capture can replace the screen palette's input, but never consumes
            // the pending window commands or marks the real window as presented.
            if self.screen_pass.is_some() {
                surface.valid = false;
            }
            return Ok(self.backend.paint(onto, &surface.next)?);
        }
        surface.valid = false;
        surface.valid = if let Some((fx, bits)) = surface.next.baked {
            self.paint_cached_effect(onto, &surface.next, (fx, bits.map(f32::from_bits)))?
        } else {
            self.backend.paint(onto, &surface.next)?
        };
        self.missed |= !surface.valid;
        std::mem::swap(&mut surface.next, &mut surface.shown);
        Ok(surface.valid)
    }

    /// Rebuild directly into the retained layer. Passes run in order, so a later
    /// layer of the same size can overwrite the input as soon as the effect reads it.
    fn paint_cached_effect(
        &mut self,
        onto: Attachment,
        scene: &Recording,
        effect: (Effect, [f32; 4]),
    ) -> Result<bool, BackendError> {
        let [width, height] = scene.size;
        let slot = match self.scratch.iter().find(|(size, _)| *size == scene.size) {
            Some(&(_, slot)) => slot,
            None => {
                let slot = self.free_slot();
                self.backend.create_target(
                    slot,
                    TextureDesc {
                        width,
                        height,
                        layers: 1,
                        filter: Filter::Nearest,
                    },
                )?;
                self.doomed.push(slot);
                self.scratch.push((scene.size, slot));
                slot
            }
        };
        self.backend.paint(Attachment::Texture(slot), scene)?;
        let mut pass = Recording::default();
        pass.restart(scene.size, [0.; 4]);
        pass.composite([0, 0, width, height]);
        pass.bind(0, TextureUse { slot, version: 0 }, Some(effect), None);
        self.backend.paint(onto, &pass)
    }

    fn release_layers(&mut self, layers: impl IntoIterator<Item = Layer>) {
        for layer in layers {
            for target in [layer.scene, layer.shaded].into_iter().flatten() {
                self.destroy_target(target);
            }
        }
    }

    fn intermediate(
        &mut self,
        target: &mut Option<Target>,
        [w, h]: [u32; 2],
    ) -> Result<TextureSlot, GraphicsError> {
        let target = match target {
            Some(t) => {
                self.resize_target(t, w, h)?;
                t
            }
            None => target.insert(self.create_target(w, h, Filter::Nearest)?),
        };
        Ok(self.slot(target.id).unwrap())
    }

    fn paint_layer(
        &mut self,
        layer: &mut Layer,
        output: &mut Recording,
        begun: &mut bool,
        snapshot: bool,
    ) -> Result<(), GraphicsError> {
        let [w, h] = layer.next.size;
        let slot = self.intermediate(&mut layer.scene, [w, h])?;
        let mut effect = layer.camera.effect.filter(|_| layer.next.baked.is_none());
        let next = &mut self.surface(Attachment::Texture(slot)).next;
        if snapshot {
            // The snapshot must leave the input available for the real frame.
            next.clone_from(&layer.next);
        } else {
            std::mem::swap(next, &mut layer.next);
        }
        let painted = self.paint_target(slot, begun);
        if !snapshot {
            std::mem::swap(
                &mut self.surface(Attachment::Texture(slot)).next,
                &mut layer.next,
            );
        }
        let mut input = painted?;
        let mapping = layer
            .camera
            .palette
            .and_then(|mode| self.mapping_table(mode).ok().map(|slot| (mode, slot)));
        if effect.is_some() && mapping.is_some() {
            let slot = self.intermediate(&mut layer.shaded, [w, h])?;
            let next = &mut self.surface(Attachment::Texture(slot)).next;
            next.restart([w, h], [0.; 4]);
            next.composite([0, 0, w, h]);
            next.bind(0, input, effect, None);
            next.sign(None);
            input = self.paint_target(slot, begun)?;
        } else if let Some(old) = layer.shaded.take() {
            self.destroy_target(old);
        }
        let mut table = None;
        if let Some((mode, slot)) = mapping {
            let (shader, params, binding) = self.mapping(mode, slot)?;
            effect = Some((shader, params));
            table = Some(binding);
        }
        output.bind(layer.batch, input, effect, table);
        Ok(())
    }

    /// Drops unused draws and updates glyph and texture versions before comparing recordings.
    fn refresh(&mut self, recording: &mut Recording) -> Result<(), BackendError> {
        recording.cut();
        recording.glyphs = self.glyphs.generation;
        for batch in &mut recording.batches {
            if let Some(used) = &mut batch.texture {
                used.version = self.textures[used.slot as usize].version;
            }
            if let Some(used) = &mut batch.palette {
                self.upload_palette(used.slot)?;
                used.version = self.textures[used.slot as usize].version;
            }
        }
        Ok(())
    }

    fn read(&mut self, slot: TextureSlot, [w, h]: [u32; 2]) -> Result<Image, GraphicsError> {
        let mut pixels = self.backend.read_target(slot)?;
        for pixel in pixels.chunks_exact_mut(4) {
            let a = u32::from(pixel[3]);
            if a != 0 && a != 255 {
                for c in &mut pixel[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Image::from_rgba8(w, h, pixels).map_err(|error| GraphicsError::Driver(error.to_string()))
    }

    pub(crate) fn check_size(&self, width: u32, height: u32) -> Result<(), GraphicsError> {
        let limit = self.backend.max_texture_size().min(u32::from(u16::MAX));
        if (1..=limit).contains(&width) && (1..=limit).contains(&height) {
            return Ok(());
        }
        Err(GraphicsError::Size {
            width,
            height,
            limit,
        })
    }

    fn slot(&self, id: TextureId) -> Option<TextureSlot> {
        self.textures
            .iter()
            .position(|texture| texture.id == Some(id))
            .map(|slot| slot as u32)
    }

    fn free_slot(&mut self) -> TextureSlot {
        let free = (0..self.textures.len()).find(|&slot| {
            self.textures[slot].id.is_none() && !self.doomed.contains(&(slot as u32))
        });
        let slot = free.unwrap_or_else(|| {
            self.textures.push(Texture::FREE);
            self.textures.len() - 1
        });
        slot as u32
    }

    fn put(&mut self, slot: TextureSlot, texture: Texture) {
        self.changes = self.changes.wrapping_add(1);
        self.textures[slot as usize] = texture;
    }

    fn free(&mut self, id: TextureId) {
        if let Some(slot) = self.slot(id) {
            self.changes = self.changes.wrapping_add(1);
            let texture = &mut self.textures[slot as usize];
            texture.id = None;
            if let Some(surface) = texture.surface.take() {
                self.release_layers(surface.layers);
            }
            self.queue.retain(|&queued| queued != slot);
            self.doomed.push(slot);
        }
    }
}

/// Draws scenes onto the window or a target. Later scenes lie above earlier ones.
///
/// Obtain a canvas from [`Graphics::window`] or [`Graphics::target`]. You can clear the scene
/// as soon as [`Canvas::draw`] returns.
pub struct Canvas<'a> {
    graphics: &'a mut Graphics,
    /// `None` when the target is gone.
    onto: Option<Attachment>,
    /// Pixels per canvas unit.
    scale: f32,
    /// The last visible draw went into a camera layer.
    processing: bool,
}

impl Canvas<'_> {
    /// Draws `scene` through `camera`, clipped to its viewport. Zones are ignored; use
    /// [`Touch::draw`](crate::Touch::draw) to make them touchable.
    ///
    /// A camera with an effect or palette draws into a separate layer. Draw a changing
    /// HUD afterward with a plain camera so the renderer can reuse the layer's pixels
    /// while repainting the window.
    pub fn draw<Z>(&mut self, scene: &Scene<Z>, camera: Camera) {
        self.draw_tape(&scene.tape, camera, false);
    }

    /// Retains the finished pixels of an opaque layer with a static camera effect.
    /// Use [`Self::draw`] for animation or translucent layers:
    /// caching rounds the effect to RGBA8 before blending with the background.
    ///
    /// Changes to the layer or effect rebuild it with a temporary texture. All
    /// consecutive draws through this camera must opt in. Cameras with a palette
    /// or without an effect follow the ordinary draw path.
    pub fn draw_cached_effect<Z>(&mut self, scene: &Scene<Z>, camera: Camera) {
        self.draw_tape(&scene.tape, camera, true);
    }

    fn draw_tape(&mut self, tape: &Tape, camera: Camera, cache: bool) {
        let Some(onto) = self.onto else {
            return;
        };
        let graphics = &mut *self.graphics;
        let textures = graphics.changes;
        let glyphs = graphics.glyphs.generation;
        let surface = graphics.surface(onto);
        let Some(mut lens) = Lens::new(camera, self.scale, surface.next.size) else {
            return;
        };
        let processed = camera.effect.is_some() || camera.palette.is_some();
        let next = if processed {
            surface.layer(camera, &mut lens, self.processing, cache)
        } else {
            &mut surface.next
        };
        self.processing = processed;
        let scene = tape.edition();
        // Measurement can enable culling between lookup and copy. Sign the draw
        // with the bounds used for the copy so both recordings converge.
        let source = |bounds: &[Vec4]| Source {
            scene,
            view: lens.view(),
            edges: lens.edges,
            textures,
            glyphs,
            culling: !bounds.is_empty(),
        };
        let mut bounds: &[Vec4] = tape.bounds.get().map_or(&[], Vec::as_slice);
        if next.keep(&source(bounds)) {
            return;
        }
        // Release the surface borrow so we can look up textures while recording.
        let mut recording = std::mem::take(next);
        // Build block bounds only for a retained scene, never for a fresh tape each frame.
        let retained = if processed {
            surface.layers[surface.used - 1]
                .scene
                .and_then(|target| graphics.slot(target.id))
                .is_some_and(|slot| graphics.surface(Attachment::Texture(slot)).shown.has(scene))
        } else {
            surface.shown.has(scene)
        };
        if retained {
            bounds = tape.measure();
        }
        recording.cut();
        graphics.copy_all(tape, bounds, &lens, onto, &mut recording);
        recording.sign(Some(source(bounds)));
        let surface = graphics.surface(onto);
        if processed {
            surface.layers[surface.used - 1].next = recording;
        } else {
            surface.next = recording;
        }
    }
}

/// Sorts runs by draw order, preserving recording order for ties.
///
/// The low 32 bits store the original run index. Subtracting the minimum order in the high
/// bits keeps the number of radix passes small even for layers far from zero.
fn sort(runs: &[Run], keys: &mut Vec<u64>, spare: &mut Vec<u64>) {
    // Limit the count table to 8 KiB per pass.
    const WIDEST: u32 = 11;
    let low = runs.iter().map(|run| run.order).min().unwrap_or(0);
    let mut used = 0;
    keys.clear();
    keys.extend((0..).zip(runs).map(|(place, run)| {
        let order = run.order.abs_diff(low);
        used |= order;
        u64::from(order) << 32 | place
    }));
    if runs.len() < 64 {
        // Comparison sorting avoids the fixed cost of initializing the count table.
        return keys.sort_unstable();
    }
    let bits = 32 - used.leading_zeros();
    let passes = bits.div_ceil(WIDEST).max(1);
    let width = bits.div_ceil(passes);
    spare.resize(runs.len(), 0);
    for pass in 0..passes {
        let digit = |key: u64| (key >> (32 + pass * width)) as usize & ((1 << width) - 1);
        let mut starts = [0u32; 1 << WIDEST];
        for &key in &*keys {
            starts[digit(key)] += 1;
        }
        let mut start = 0;
        for count in &mut starts[..1 << width] {
            start += std::mem::replace(count, start);
        }
        for &key in &*keys {
            let start = &mut starts[digit(key)];
            spare[*start as usize] = key;
            *start += 1;
        }
        std::mem::swap(keys, spare);
    }
}

/// A camera in pixels.
struct Lens {
    zoom: Vec2,
    offset: Vec2,
    /// The viewport's edges `[left, top, right, bottom]` in whole pixels.
    edges: [u32; 4],
}

impl Lens {
    /// Returns `None` when nothing would be visible.
    fn new(camera: Camera, scale: f32, size: [u32; 2]) -> Option<Self> {
        let zoom = camera.viewport.size() * scale / camera.world.size();
        let offset = camera.viewport.origin() * scale - camera.world.origin() * zoom;
        let sound = zoom.is_finite() && zoom.min_element() > 0.0 && offset.is_finite();
        let all = [0, 0, size[0], size[1]];
        let corners = [
            camera.viewport.origin() * scale,
            (camera.viewport.origin() + camera.viewport.size()) * scale,
        ];
        let edges = pixels(corners, all)?;
        sound.then_some(Self {
            zoom,
            offset,
            edges,
        })
    }

    /// Scale and offset from scene units to pixels.
    fn view(&self) -> [f32; 4] {
        [self.zoom.x, self.zoom.y, self.offset.x, self.offset.y]
    }

    /// The visible part of a clip rectangle as `[x, y, width, height]`.
    fn scissor(&self, clip: Option<Rect>) -> Option<[u32; 4]> {
        let [left, top, right, bottom] = match clip {
            None => self.edges,
            Some(clip) => {
                let corner = |at: Vec2| at * self.zoom + self.offset;
                let corners = [corner(clip.origin()), corner(clip.origin() + clip.size())];
                pixels(corners, self.edges)?
            }
        };
        Some([left, top, right - left, bottom - top])
    }

    /// Clip thresholds in scene units: `[left, top, -right, -bottom]`, with padding.
    /// A block is outside the clip if any component of [`Tape::bounds`] falls below its threshold.
    fn edges(&self, [x, y, width, height]: [u32; 4]) -> Vec4 {
        let unit = |x: u32, y: u32| (Vec2::new(x as f32, y as f32) - self.offset) / self.zoom;
        let (from, to) = (unit(x, y), unit(x + width, y + height));
        // Include antialiased edges even when the camera scales the axes differently.
        let soft = 2.0 / (self.zoom.x * self.zoom.y).sqrt();
        Vec4::new(from.x, from.y, -to.x, -to.y) - soft
    }
}

/// Rounds two corners to pixels within `edges`. `None` when nothing is left.
fn pixels([from, to]: [Vec2; 2], edges: [u32; 4]) -> Option<[u32; 4]> {
    // Casting saturates, so far away corners end up at the edges.
    let (left, top) = (from.x.round() as u32, from.y.round() as u32);
    let (right, bottom) = (to.x.round() as u32, to.y.round() as u32);
    let result = [
        left.max(edges[0]),
        top.max(edges[1]),
        right.min(edges[2]),
        bottom.min(edges[3]),
    ];
    (result[0] < result[2] && result[1] < result[3]).then_some(result)
}

impl Graphics {
    /// Appends the scene's runs in draw order without reordering the scene itself.
    fn copy_all(
        &mut self,
        tape: &Tape,
        bounds: &[Vec4],
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) {
        let mut order = std::mem::take(&mut self.sorted);
        if tape.unsorted {
            sort(&tape.runs, &mut order, &mut self.spare);
        }
        if bounds.is_empty() {
            self.copy_runs(tape, &order, lens, onto, recording);
        } else {
            self.copy_measured(tape, bounds, &order, lens, onto, recording);
        }
        self.sorted = order;
    }

    /// `order` is scratch data unless `tape.unsorted` is set.
    #[inline(never)]
    fn copy_runs(
        &mut self,
        tape: &Tape,
        order: &[u64],
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) {
        let mut last = None;
        if tape.unsorted {
            for &key in order {
                let run = &tape.runs[key as u32 as usize];
                if !join(tape, run, last, recording) {
                    last = self.copy(tape, run, lens, onto, recording);
                }
            }
        } else {
            for run in &tape.runs {
                if !join(tape, run, last, recording) {
                    last = self.copy(tape, run, lens, onto, recording);
                }
            }
        }
    }

    // Keep block visibility checks out of the common path for text and short runs.
    #[inline(never)]
    fn copy_measured(
        &mut self,
        tape: &Tape,
        bounds: &[Vec4],
        order: &[u64],
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) {
        let mut last = None;
        for place in 0..tape.runs.len() {
            let sorted = order.get(place).filter(|_| tape.unsorted);
            let run = &tape.runs[sorted.map_or(place, |&key| key as u32 as usize)];
            if run.is_long() {
                self.copy_visible(tape, run, bounds, lens, onto, recording);
                last = None;
            } else if !join(tape, run, last, recording) {
                last = self.copy(tape, run, lens, onto, recording);
            }
        }
    }

    /// Copies contiguous spans of a long run, skipping only blocks known to be outside the clip.
    fn copy_visible(
        &mut self,
        tape: &Tape,
        run: &Run,
        bounds: &[Vec4],
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) {
        let Some(scissor) = lens.scissor(tape.clip(run.clip)) else {
            return;
        };
        let edges = lens.edges(scissor);
        let hidden = |at: u32| {
            let block = bounds.get(at as usize / BLOCK);
            block.is_some_and(|all| all.cmplt(edges).any())
        };
        let end = run.first + run.count;
        let next = |at: u32| ((at / BLOCK as u32 + 1) * BLOCK as u32).min(end);
        let mut at = run.first;
        while at < end {
            let first = at;
            while at < end && !hidden(at) {
                at = next(at);
            }
            if at > first {
                let count = at - first;
                let part = Run {
                    first,
                    count,
                    ..*run
                };
                self.copy(tape, &part, lens, onto, recording);
            }
            while at < end && hidden(at) {
                at = next(at);
            }
        }
    }

    /// Returns the copied instance run for [`join`], or `None` to skip that optimization.
    fn copy<'t>(
        &mut self,
        tape: &'t Tape,
        run: &'t Run,
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) -> Option<&'t Run> {
        let (first, count) = (run.first as usize, run.count as usize);
        let scissor = lens.scissor(tape.clip(run.clip))?;
        let (texture, palette) = match run.texture {
            None => (None, None),
            Some(picture) => {
                let slot = self
                    .slot(picture.texture)
                    .filter(|&slot| onto != Attachment::Texture(slot));
                let table = self.palette_binding(picture.original, picture.palette);
                let (Some(slot), Ok(table)) = (slot, table) else {
                    self.copy_without_pictures(tape, run, lens, onto, recording);
                    return None;
                };
                (Some(TextureUse { slot, version: 0 }), table)
            }
        };
        let mut batch = Batch {
            kind: Kind::Instances,
            texture,
            palette,
            scissor,
            view: lens.view(),
            first: recording.instances.len() as u32,
            count: run.count,
            params: 0,
        };
        match run.kind {
            RunKind::Instances => recording
                .instances
                .extend_from_slice(&tape.instances[first..first + count]),
            RunKind::Effect(effect) => {
                batch.kind = Kind::Effect(effect.0);
                batch.params = recording.params.len() as u32;
                let params = run.params as usize;
                recording
                    .instances
                    .extend_from_slice(&tape.instances[first..first + count]);
                recording
                    .params
                    .extend_from_slice(&tape.params[params..params + count]);
            }
            RunKind::Text => {
                self.set_type(tape, &tape.instances[first..first + count], lens, recording);
                batch.count = recording.instances.len() as u32 - batch.first;
            }
            RunKind::Quads => {
                batch.kind = Kind::Quads;
                batch.first = recording.vertices.len() as u32 / 4;
                recording
                    .vertices
                    .extend_from_slice(&tape.vertices[first * 4..(first + count) * 4]);
            }
        }
        if batch.count > 0 {
            add_batch(&mut recording.batches, batch);
        }
        (run.kind == RunKind::Instances).then_some(run)
    }

    /// Draws the shapes of a run whose picture is gone.
    #[cold]
    fn copy_without_pictures(
        &mut self,
        tape: &Tape,
        run: &Run,
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) {
        let visible = |paint: u32| paint & 15 != paint::PICTURE;
        for item in run.first..run.first + run.count {
            let paint = match run.kind {
                RunKind::Quads => tape.vertices[item as usize * 4].paint,
                _ => tape.instances[item as usize].paint,
            };
            if visible(paint) {
                let single = Run {
                    first: item,
                    count: 1,
                    texture: None,
                    ..*run
                };
                self.copy(tape, &single, lens, onto, recording);
            }
        }
    }

    /// Turns letters into glyph instances at the pixel size they will have.
    fn set_type(
        &mut self,
        tape: &Tape,
        letters: &[Instance],
        lens: &Lens,
        recording: &mut Recording,
    ) {
        let zoom = lens.zoom;
        let shrink = zoom.recip();
        let mut last = u64::MAX;
        let (mut strike, mut stretch) = (0, Vec2::ONE);
        for letter in letters {
            let [glyph, font, ..] = letter.data;
            let size = letter.half[0];
            let face = &tape.fonts[usize::from(font)];
            // Reuse the strike and stretch while font and size match exactly.
            let look = u64::from(size.to_bits()) << 16 | u64::from(font);
            if last != look {
                last = look;
                let pixels = size * zoom.y;
                let raster = raster_size(pixels);
                strike = self.glyphs.strike(face, raster);
                // Glyphs keep their rasterized pixels unless the camera stretches them or they
                // are larger than the page allows.
                stretch = if f32::from(raster) == pixels.round() && zoom.x == zoom.y {
                    Vec2::ONE
                } else {
                    zoom * size / f32::from(raster)
                };
            }
            let Some(glyph) = self.glyphs.find(strike, face, glyph) else {
                continue;
            };
            let pen = Vec2::from(letter.center) * zoom + lens.offset;
            let corner = nearest(pen + Vec2::new(glyph.left, glyph.top) * stretch);
            let extent = Vec2::new(f32::from(glyph.area[2]), f32::from(glyph.area[3]));
            let half = extent * stretch * 0.5;
            recording.instances.push(Instance {
                center: ((corner + half - lens.offset) * shrink).into(),
                half: (half * shrink).into(),
                data: glyph.area,
                ..*letter
            });
        }
    }
}

/// Rounds to whole pixels without a library call on any processor. Exact for every position
/// that could be on a screen.
#[inline]
fn nearest(at: Vec2) -> Vec2 {
    // Floats this large have no fraction, so adding it rounds, halves towards even numbers.
    const LARGE: Vec2 = Vec2::splat(12_582_912.0);
    let even = (at + LARGE) - LARGE;
    // Halves go up instead, or two letters half a pixel off would drift apart.
    let up = |even: f32, at: f32| if at - even == 0.5 { even + 1.0 } else { even };
    Vec2::new(up(even.x, at.x), up(even.y, at.y))
}

/// Appends compatible instances directly to the last batch. Untextured instances can use
/// any bound texture, but a textured run cannot change the batch's texture.
// Sorted scenes often have just one instance per run.
#[allow(clippy::inline_always)]
#[inline(always)]
fn join(tape: &Tape, run: &Run, last: Option<&Run>, recording: &mut Recording) -> bool {
    let (Some(last), Some(batch)) = (last, recording.batches.last_mut()) else {
        return false;
    };
    let fits = run.texture.is_none() || run.texture == last.texture;
    if run.kind != last.kind || !fits || run.clip != last.clip {
        return false;
    }
    let first = run.first as usize;
    match &tape.instances[first..first + run.count as usize] {
        [item] => recording.instances.push(*item),
        items => recording.instances.extend_from_slice(items),
    }
    batch.count += run.count;
    true
}

/// Joins `batch` to the last one when a single draw call can paint both.
fn add_batch(batches: &mut Vec<Batch>, batch: Batch) {
    if let Some(last) = batches.last_mut() {
        let fits = batch.texture.is_none()
            || last.texture.is_none()
            || (last.texture == batch.texture && last.palette == batch.palette);
        if last.count != 0
            && last.kind == batch.kind
            && fits
            && last.scissor == batch.scissor
            && last.view == batch.view
        {
            last.texture = last.texture.or(batch.texture);
            last.palette = last.palette.or(batch.palette);
            last.count += batch.count;
            return;
        }
    }
    batches.push(batch);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Group;

    #[cfg(feature = "testkit")]
    #[test]
    fn camera_mapping_preserves_group_opacity_on_borders_and_fills() {
        let mut stage = crate::testkit::Stage::new(8., 8.).unwrap();
        let red = Color::hex(0xff0000);
        let p = stage.graphics().create_palette(&[red]).unwrap();
        let mut scene = Scene::new();
        let shape = crate::Shape::rect((8., 8.), Color::WHITE).with_border(2., Color::BLACK);
        scene.group(
            Group {
                opacity: 0.5,
                ..Group::default()
            },
            |s| s.shape((4., 4.), shape),
        );
        stage.frame(0., &mut |frame| {
            let view = frame
                .screen
                .camera()
                .with_palette(crate::ScreenPalette::Nearest(p));
            frame.graphics.window(Color::TRANSPARENT).draw(&scene, view);
            crate::Flow::Wait
        });
        let image = stage.picture().unwrap();
        assert_eq!([0, 4].map(|x| image.pixel(x, 4)), [Some(red.faded(0.5)); 2]);
    }

    #[cfg(all(feature = "testkit", target_os = "linux"))]
    #[test]
    fn failed_table_upload_rolls_back_the_whole_atlas() {
        let mut graphics = Graphics::new(crate::platform::offscreen().unwrap());
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        let region = atlas
            .add_indexed(1, 1, &[0], None, &[Color::WHITE])
            .unwrap();
        let independent = graphics.create_palette(&[Color::WHITE]).unwrap();
        // Force the driver to reject the second table after the first is live.
        atlas
            .palettes
            .push((crate::Palette(TextureId::new()), vec![]));
        assert!(matches!(
            graphics.load(atlas),
            Err(GraphicsError::Driver(_))
        ));
        assert!(graphics.validate_palette(region, independent).is_err());
        graphics
            .set_palette_slot(independent, 0, Color::BLACK)
            .unwrap();
    }

    #[cfg(feature = "testkit")]
    #[test]
    fn screen_palette_recovers_after_an_oversized_window() {
        let mut graphics = Graphics::new(Box::new(crate::gpu::blind::Blind));
        let p = graphics.create_palette(&[Color::WHITE]).unwrap();
        graphics
            .set_screen_palette(Some(crate::ScreenPalette::Nearest(p)))
            .unwrap();
        graphics.begin_frame([u32::MAX, 1], 1.);
        graphics.window(Color::BLACK);
        assert!(matches!(
            graphics.end_frame(),
            Err(GraphicsError::Size { .. })
        ));
        graphics.begin_frame([4, 1], 1.);
        graphics.window(Color::BLACK);
        assert!(graphics.end_frame().unwrap());
    }

    #[test]
    fn sorting_keeps_equal_orders_in_place_whatever_their_range() {
        let mut seed = 7u32;
        let (mut keys, mut spare) = (Vec::new(), Vec::new());
        for (count, range) in [(9, 5), (64, 1), (300, 700), (300, 9_999), (500, u32::MAX)] {
            let mut scene = Scene::new();
            for _ in 0..count {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let order = ((seed ^ seed >> 15) % range).wrapping_sub(range / 2) as i32;
                scene.group(Group::ordered(order), |scene| {
                    scene.panel(Rect::default(), 0.0, Color::WHITE);
                });
            }
            let runs = &scene.tape.runs;
            sort(runs, &mut keys, &mut spare);
            let sorted: Vec<_> = keys.iter().map(|&key| key as u32 as usize).collect();
            let mut expected: Vec<_> = (0..runs.len()).collect();
            expected.sort_by_key(|&place| runs[place].order);
            assert_eq!(sorted, expected, "{count} runs with {range} orders");
        }
    }

    #[test]
    fn letters_snap_to_the_nearest_pixel_and_halves_go_up() {
        for i in -40_000..40_000 {
            let at = Vec2::new(i as f32 / 8.0, i as f32 * 0.377);
            assert_eq!(nearest(at), (at + 0.5).floor(), "{at}");
        }
    }
}

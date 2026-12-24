//! Owns loaded pictures and turns finished scenes into the least GPU work that shows them.
//!
//! Scenes drawn during a frame are copied into one recording per attachment. When the frame
//! ends, an attachment whose recording equals what it already shows is left alone: a resting
//! window or a cached backdrop then costs a comparison instead of a repaint.

use crate::atlas::TextureId;
use crate::font::{raster_size, Glyphs};
use crate::gpu::{
    paint, Attachment, Backend, BackendError, Batch, Filter, Instance, Kind, Recording,
    TextureDesc, TextureSlot, TextureUse,
};
use crate::scene::{Run, RunKind, Tape};
use crate::{Atlas, AtlasBuilder, Camera, Color, Effect, Image, Rect, Region, Scene};
use glam::Vec2;
use std::fmt;

/// Loads pictures and draws scenes.
///
/// A game receives it twice: once at the start, to load art, and in every
/// [`Frame`](crate::Frame), to draw. Atlases, effects and targets are named by small copyable
/// values that stay valid until they are freed. A name whose picture is gone draws nothing.
///
/// Drawing records. The GPU work happens after the frame, and only for the window and those
/// targets whose recording differs from what they already show.
pub struct Graphics {
    backend: Box<dyn Backend>,
    textures: Vec<Texture>,
    /// Freed during this frame, whose recordings may still show them.
    doomed: Vec<TextureSlot>,
    /// Name and source of every compiled effect.
    effects: Vec<(String, String)>,
    glyphs: Glyphs,
    window: Surface,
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
    /// Order and position of each run, packed so that sorting compares plain numbers.
    sorted: Vec<u64>,
}

/// One slot. Without an id it is free.
struct Texture {
    id: Option<TextureId>,
    /// Counts repaints of a target. Starts at a number no other picture ever has, so a reused
    /// slot never passes for the picture it held before.
    version: u64,
    /// Present on targets.
    surface: Option<Box<Surface>>,
    /// Kept for resizing a target.
    filter: Filter,
}

impl Texture {
    fn new(id: TextureId, target: Option<Filter>) -> Self {
        Self {
            id: Some(id),
            version: id.first_version(),
            surface: target.map(|_| Box::default()),
            filter: target.unwrap_or(Filter::Nearest),
        }
    }

    const FREE: Self = Self {
        id: None,
        version: 0,
        surface: None,
        filter: Filter::Nearest,
    };
}

/// What an attachment shows and what it should show next.
#[derive(Default)]
struct Surface {
    next: Recording,
    shown: Recording,
    /// Whether `next` was recorded in this frame.
    recorded: bool,
    /// Whether the attachment still shows `shown`.
    valid: bool,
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
            page: 0,
            area: [0, 0, self.size[0], self.size[1]],
        }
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
    /// An effect does not compile. The text names the line in its source.
    Effect(String),
    /// The target no longer exists.
    TargetGone,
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
            doomed: Vec::new(),
            effects: Vec::new(),
            glyphs: Glyphs::default(),
            window: Surface::default(),
            onto: Attachment::Window,
            size: [1, 1],
            scale: 1.0,
            queue: Vec::new(),
            missed: false,
            sorted: Vec::new(),
        }
    }

    /// Uploads the pages of an atlas. Its regions show their pictures from now on.
    ///
    /// # Errors
    ///
    /// Returns an error when a page is too large for the GPU or the driver fails.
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
        self.textures[slot as usize] = Texture::new(atlas.id, None);
        Ok(Atlas(atlas.id))
    }

    /// Frees the pages of an atlas. Its regions draw nothing from now on.
    pub fn unload(&mut self, atlas: Atlas) {
        self.free(atlas.0);
    }

    /// Compiles an effect for [`Sprite::with_effect`](crate::Sprite::with_effect). `name`
    /// appears in error messages. Loading the same name and source again returns the first one.
    ///
    /// `source` defines `vec4 effect(vec2 uv)` in the part of GLSL that Metal shares. `uv` runs
    /// from `(0, 0)` at the top left of the picture to `(1, 1)`. The function can read
    /// `picture(uv)`, which never shows a neighboring picture, the picture's `size` in pixels
    /// and the four `params` of the sprite. Colors are multiplied by their alpha.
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
        self.textures[slot as usize] = Texture::new(id, Some(filter));
        Ok(Target {
            id,
            size: [width as u16, height as u16],
        })
    }

    /// Gives `target` this size in pixels. Does nothing when it already has it; otherwise it
    /// starts out transparent again and regions taken from it before draw nothing.
    ///
    /// # Errors
    ///
    /// Returns an error when the target is gone or cannot have this size. It then keeps its old
    /// size.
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

    /// Frees an offscreen picture.
    pub fn destroy_target(&mut self, target: Target) {
        self.free(target.id);
    }

    /// The window, painted over with `clear`. Positions are points.
    ///
    /// A frame that never asks for the window leaves the last picture in place. Asking again
    /// starts over.
    pub fn window(&mut self, clear: Color) -> Canvas<'_> {
        let surface = &mut self.window;
        surface.next.restart(self.size, clear.premultiplied());
        surface.recorded = true;
        let scale = self.scale;
        Canvas {
            graphics: self,
            onto: Some(Attachment::Window),
            scale,
        }
    }

    /// An offscreen picture, painted over with `clear`. Positions are pixels.
    ///
    /// Targets are painted before the window, in the order they were first asked for, so one
    /// target can show another. A target never shows itself.
    ///
    /// Record a target every frame it is shown. It is only painted again when the recording,
    /// the clear color or a picture used in it changed.
    pub fn target(&mut self, target: Target, clear: Color) -> Canvas<'_> {
        let slot = self.slot(target.id);
        if let Some(slot) = slot {
            let surface = self.surface(Attachment::Texture(slot));
            let size = target.size.map(u32::from);
            surface.next.restart(size, clear.premultiplied());
            if !std::mem::replace(&mut surface.recorded, true) {
                self.queue.push(slot);
            }
        }
        Canvas {
            graphics: self,
            onto: slot.map(Attachment::Texture),
            scale: 1.0,
        }
    }

    /// Copies what `target` shows, including this frame's drawing so far. Waits for the GPU, so
    /// keep it to photos and tests.
    ///
    /// # Errors
    ///
    /// Returns an error when the target is gone or the driver fails.
    pub fn capture(&mut self, target: Target) -> Result<Image, GraphicsError> {
        let slot = self.slot(target.id).ok_or(GraphicsError::TargetGone)?;
        self.paint(false)?;
        self.read(slot, target.size.map(u32::from))
    }

    /// Copies what was drawn onto the window in this frame so far. Waits for the GPU, so keep
    /// it to photos and tests.
    ///
    /// # Errors
    ///
    /// Returns an error when the driver fails.
    pub fn capture_window(&mut self) -> Result<Image, GraphicsError> {
        let [width, height] = self.size;
        let copy = self.create_target(width, height, Filter::Nearest)?;
        let slot = self.slot(copy.id).ok_or(GraphicsError::TargetGone)?;
        let result = self.paint(false).and_then(|_| {
            let mut next = std::mem::take(&mut self.window.next);
            self.refresh(&mut next);
            self.backend.begin();
            let painted = self.backend.paint(Attachment::Texture(slot), &next);
            self.backend.end();
            self.window.next = next;
            painted.map_err(GraphicsError::from)?;
            self.read(slot, [width, height])
        });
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
        let painted = self.paint(true);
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
    #[cfg(feature = "testkit")]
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

    fn paint(&mut self, window: bool) -> Result<bool, GraphicsError> {
        self.glyphs.upload(&mut *self.backend)?;
        let mut begun = false;
        let mut result = Ok(false);
        let mut queue = std::mem::take(&mut self.queue);
        for slot in queue.drain(..) {
            let texture = &mut self.textures[slot as usize];
            let mut surface = texture.surface.take().expect("only targets are queued");
            surface.recorded = false;
            let painted = self.show(Attachment::Texture(slot), &mut surface, &mut begun);
            let texture = &mut self.textures[slot as usize];
            texture.surface = Some(surface);
            result = painted.and_then(|painted| {
                texture.version += u64::from(painted);
                result
            });
        }
        self.queue = queue;
        if window && self.window.recorded {
            let mut surface = std::mem::take(&mut self.window);
            let painted = self.show(self.onto, &mut surface, &mut begun);
            self.window = surface;
            result = result.and(painted);
        }
        if begun {
            self.backend.end();
        }
        result.map_err(GraphicsError::from)
    }

    /// Paints a surface unless it already shows the same thing.
    fn show(
        &mut self,
        onto: Attachment,
        surface: &mut Surface,
        begun: &mut bool,
    ) -> Result<bool, BackendError> {
        self.refresh(&mut surface.next);
        if surface.valid && surface.next.matches(&surface.shown) {
            return Ok(false);
        }
        if !std::mem::replace(begun, true) {
            self.backend.begin();
        }
        surface.valid = false;
        surface.valid = self.backend.paint(onto, &surface.next)?;
        self.missed |= !surface.valid;
        std::mem::swap(&mut surface.next, &mut surface.shown);
        Ok(surface.valid)
    }

    /// Notes which version of each picture a recording is about to show.
    fn refresh(&self, recording: &mut Recording) {
        recording.glyphs = self.glyphs.generation;
        for batch in &mut recording.batches {
            if let Some(used) = &mut batch.texture {
                used.version = self.textures[used.slot as usize].version;
            }
        }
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

    fn check_size(&self, width: u32, height: u32) -> Result<(), GraphicsError> {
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

    fn free(&mut self, id: TextureId) {
        if let Some(slot) = self.slot(id) {
            let texture = &mut self.textures[slot as usize];
            (texture.id, texture.surface) = (None, None);
            self.queue.retain(|&queued| queued != slot);
            self.doomed.push(slot);
        }
    }
}

/// Draws scenes onto the window or a target. Later scenes lie above earlier ones.
///
/// Comes from [`Graphics::window`] and [`Graphics::target`]. Drawing copies the scene, so it can
/// be cleared right away.
pub struct Canvas<'a> {
    graphics: &'a mut Graphics,
    /// `None` when the target is gone.
    onto: Option<Attachment>,
    /// Pixels per canvas unit.
    scale: f32,
}

impl Canvas<'_> {
    /// Draws `scene` through `camera`, clipped to its viewport. Zones are ignored; use
    /// [`Touch::draw`](crate::Touch::draw) to make them touchable.
    pub fn draw<Z>(&mut self, scene: &Scene<Z>, camera: Camera) {
        self.draw_tape(&scene.tape, camera);
    }

    fn draw_tape(&mut self, tape: &Tape, camera: Camera) {
        let Some(onto) = self.onto else {
            return;
        };
        let graphics = &mut *self.graphics;
        // Taken out so the pictures it shows can be looked up meanwhile.
        let mut recording = std::mem::take(&mut graphics.surface(onto).next);
        if let Some(lens) = Lens::new(camera, self.scale, recording.size) {
            let mut order = std::mem::take(&mut graphics.sorted);
            let mut last = None;
            if tape.unsorted {
                order.clear();
                order.extend((0..).zip(&tape.runs).map(|(place, run)| {
                    // Flipping the sign bit makes negative orders the smallest.
                    u64::from(run.order as u32 ^ 1 << 31) << 32 | place
                }));
                order.sort_unstable();
                for &key in &order {
                    let run = &tape.runs[key as u32 as usize];
                    last = graphics.copy(tape, run, last, &lens, onto, &mut recording);
                }
            } else {
                for run in &tape.runs {
                    last = graphics.copy(tape, run, last, &lens, onto, &mut recording);
                }
            }
            graphics.sorted = order;
        }
        graphics.surface(onto).next = recording;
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

    /// The corners of a clip rectangle in scene units, widened by the soft edge of a shape.
    fn window(&self, [x, y, width, height]: [u32; 4]) -> [Vec2; 2] {
        let unit = |x: u32, y: u32| (Vec2::new(x as f32, y as f32) - self.offset) / self.zoom;
        let edge = 2.0 / (self.zoom.x * self.zoom.y).sqrt();
        [unit(x, y) - edge, unit(x + width, y + height) + edge]
    }
}

/// Whether any part of `item` may lie within a window, whatever its angle.
#[inline]
fn shows([from, to]: [Vec2; 2], item: &Instance) -> bool {
    let (center, half) = (Vec2::from(item.center), Vec2::from(item.half).abs());
    let reach = half.x + half.y;
    (center + reach).cmpge(from).all() && (center - reach).cmple(to).all()
}

/// Items that are painted or left out together. Telling every item apart would cost more than
/// painting a few hidden ones.
const BLOCK: usize = 64;

/// Copies the blocks of `items` that show something within a window.
#[inline]
fn copy_visible(items: &[Instance], window: [Vec2; 2], onto: &mut Vec<Instance>) {
    for block in items.chunks(BLOCK) {
        if block.iter().any(|item| shows(window, item)) {
            onto.extend_from_slice(block);
        }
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
    /// Copies one run of a scene into the recording of an attachment. Returns the run whose
    /// batch the next one may join, to be handed back as `last`.
    fn copy<'t>(
        &mut self,
        tape: &'t Tape,
        run: &'t Run,
        last: Option<(&'t Run, [Vec2; 2])>,
        lens: &Lens,
        onto: Attachment,
        recording: &mut Recording,
    ) -> Option<(&'t Run, [Vec2; 2])> {
        let (first, count) = (run.first as usize, run.count as usize);
        // Neighbors in a sorted scene mostly differ in their order alone.
        if let (Some((last, window)), Some(batch)) = (last, recording.batches.last_mut()) {
            let fits = run.texture.is_none() || run.texture == last.texture;
            if run.kind == last.kind && fits && run.clip == last.clip {
                let items = &tape.instances[first..first + count];
                copy_visible(items, window, &mut recording.instances);
                batch.count = recording.instances.len() as u32 - batch.first;
                return Some((last, window));
            }
        }
        let scissor = lens.scissor(run.clip)?;
        let texture = match run.texture {
            None => None,
            Some(id) => match self.slot(id) {
                Some(slot) if onto != Attachment::Texture(slot) => {
                    Some(TextureUse { slot, version: 0 })
                }
                _ => {
                    self.copy_without_pictures(tape, run, lens, onto, recording);
                    return None;
                }
            },
        };
        let mut batch = Batch {
            kind: Kind::Instances,
            texture,
            scissor,
            view: [lens.zoom.x, lens.zoom.y, lens.offset.x, lens.offset.y],
            first: recording.instances.len() as u32,
            count: run.count,
            params: 0,
        };
        let window = lens.window(scissor);
        match run.kind {
            RunKind::Instances => {
                let items = &tape.instances[first..first + count];
                copy_visible(items, window, &mut recording.instances);
                batch.count = recording.instances.len() as u32 - batch.first;
            }
            RunKind::Effect(effect) => {
                batch.kind = Kind::Effect(effect.0);
                batch.params = recording.params.len() as u32;
                let items = &tape.instances[first..first + count];
                let params = &tape.params[run.params as usize..][..count];
                for (items, params) in items.chunks(BLOCK).zip(params.chunks(BLOCK)) {
                    if items.iter().any(|item| shows(window, item)) {
                        recording.instances.extend_from_slice(items);
                        recording.params.extend_from_slice(params);
                    }
                }
                batch.count = recording.instances.len() as u32 - batch.first;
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
        (run.kind == RunKind::Instances && batch.count > 0).then_some((run, window))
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
                self.copy(tape, &single, None, lens, onto, recording);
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
        let mut last = (f32::NAN, u16::MAX);
        let (mut strike, mut stretch) = (0, Vec2::ONE);
        for letter in letters {
            let [glyph, font, ..] = letter.data;
            let size = letter.half[0];
            let face = &tape.fonts[usize::from(font)];
            if last != (size, font) {
                last = (size, font);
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

/// Joins `batch` to the last one when a single draw call can paint both.
fn add_batch(batches: &mut Vec<Batch>, batch: Batch) {
    if let Some(last) = batches.last_mut() {
        let fits =
            batch.texture.is_none() || last.texture.is_none() || last.texture == batch.texture;
        if last.kind == batch.kind
            && fits
            && last.scissor == batch.scissor
            && last.view == batch.view
        {
            last.texture = last.texture.or(batch.texture);
            last.count += batch.count;
            return;
        }
    }
    batches.push(batch);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_snap_to_the_nearest_pixel_and_halves_go_up() {
        for i in -40_000..40_000 {
            let at = Vec2::new(i as f32 / 8.0, i as f32 * 0.377);
            assert_eq!(nearest(at), (at + 0.5).floor(), "{at}");
        }
    }
}

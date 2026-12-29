//! Records drawing commands and named hit areas independently of the window and renderer.
//!
//! A scene owns its recording. Texture and palette handles neither snapshot their
//! pixels nor keep the underlying graphics resources alive.

use crate::atlas::TextureId;
use crate::font::Font;
use crate::gpu::{paint, Instance, Vertex};
use crate::shape::{line, stroke};
use crate::{Color, Effect, Filter, Group, Palette, Rect, Region, Shape, Sprite};
use glam::{Vec2, Vec4};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// One corner of [`Scene::quad`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Corner {
    /// Position.
    pub at: Vec2,
    /// The part of the picture shown there, in pixels of the region. May be fractional.
    pub texel: Vec2,
    /// Multiplies the picture. Colors blend smoothly between corners.
    pub color: Color,
}

/// A recording of sprites, shapes, text and touch zones.
///
/// Later items draw above earlier ones unless you change group order with [`Group::ordered`].
/// Reuse a static scene across frames or call [`Scene::clear`] to rebuild it with the same buffers.
/// Draw static scenes first when layering allows it. The renderer can reuse draw data up to
/// the first change in scene, view or resources.
/// When draw order permits, record nearby sprites together. In long runs the renderer can
/// skip a whole block of consecutive sprites if its bounds fall outside the camera's clip.
///
/// `Z` names the zones. A game usually has one enum for everything touchable; a scene without
/// zones is a plain `Scene`.
///
/// Use [`crate::Touch::draw`] to register zones while drawing. [`crate::Canvas::draw`] draws
/// only the visual commands.
///
/// # Examples
///
/// Recording needs neither a window nor a GPU, so rules and tests can look at a scene:
///
/// ```
/// use oxirea::prelude::*;
///
/// let mut scene = Scene::default();
/// let button = Rect::new(20.0, 20.0, 120.0, 44.0);
/// scene.panel(button, 8.0, Color::hex(0x33415C));
/// scene.shape(button.center(), Shape::ring(12.0, 3.0, Color::WHITE));
/// scene.zone("play", button);
/// assert_eq!(scene.len(), 2); // Zones are not visible.
///
/// scene.clear();
/// assert!(scene.is_empty());
/// ```
#[derive(Clone, Debug)]
pub struct Scene<Z = ()> {
    pub(crate) tape: Tape,
    pub(crate) zones: Vec<Zone<Z>>,
}

/// A touchable rectangle in scene units.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Zone<Z> {
    pub name: Z,
    pub area: Rect,
    pub drags: bool,
    /// Order among its neighbors, then the place in the recording.
    pub rank: (i32, u32),
}

impl<Z> Default for Scene<Z> {
    fn default() -> Self {
        Self {
            tape: Tape::default(),
            zones: Vec::new(),
        }
    }
}

impl Scene {
    /// An empty scene without zones. One with zones starts as `Scene::default()`.
    pub fn new() -> Self {
        Self::default()
    }
}

impl<Z> Scene<Z> {
    /// Forgets everything recorded but keeps the memory for the next recording.
    pub fn clear(&mut self) {
        self.tape.clear();
        self.zones.clear();
    }

    /// Counts recorded drawing items before clipping or batching. Each inked glyph
    /// and each quad of a joined stroke counts separately. Zones do not count.
    pub fn len(&self) -> usize {
        self.tape.instances.len() + self.tape.vertices.len() / 4
    }

    /// Whether the scene has no drawing items. A scene with only touch zones is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Places the sprite's anchor at `at` in scene units. An empty region records nothing.
    // Inlining avoids wide loads from a sprite passed on the stack in smaller writes.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub fn sprite(&mut self, at: impl Into<Vec2>, sprite: Sprite) {
        if !sprite.region.is_empty() {
            self.tape.sprite(at.into(), &sprite);
        }
    }

    /// Places a [`Shape`] at its anchor, centered on `at` by default.
    #[inline]
    pub fn shape(&mut self, at: impl Into<Vec2>, shape: Shape) {
        self.tape.shape(shape.instance(at.into()));
    }

    /// A filled rectangle with rounded corners, the usual ground for buttons and boxes.
    ///
    /// With a `radius` of zero its edges are hard, so panels that touch show no seam.
    #[inline]
    pub fn panel(&mut self, rect: Rect, radius: f32, color: Color) {
        let shape = Shape::rect(rect.size(), color).with_corner(radius);
        self.tape.shape(shape.instance(rect.center()));
    }

    /// A straight stroke with flat ends.
    pub fn line(&mut self, from: impl Into<Vec2>, to: impl Into<Vec2>, width: f32, color: Color) {
        self.tape.shape(line(from.into(), to.into(), width, color));
    }

    /// Joins straight segments through `points`, beveling sharp turns. Consecutive
    /// duplicates are ignored. Repeat the first point at the end to close the path.
    pub fn stroke(&mut self, points: &[Vec2], width: f32, color: Color) {
        // The exact bits, so thin strokes keep their width in tiny scene units.
        let bits = (width * 0.5 * self.tape.place.scale).to_bits();
        let bounds = [bits as u16, (bits >> 16) as u16, 0, 0];
        let scale = self.tape.place.scale;
        stroke(
            points,
            width,
            #[inline(always)]
            |corners| {
                self.tape.quad(None, |i| {
                    let (at, texel, side) = corners[i];
                    Vertex {
                        at: (at + texel).into(),
                        texel: (texel * scale).into(),
                        bounds,
                        color: color.bytes(),
                        paint: paint::STROKE | side << paint::EXTRA,
                    }
                });
            },
        );
    }

    /// A filled triangle.
    pub fn triangle(&mut self, corners: [Vec2; 3], color: Color) {
        let [a, b, c] = corners.map(|at| Corner {
            at,
            texel: Vec2::ZERO,
            color,
        });
        self.quad(None, [a, b, c, c]);
    }

    /// Four corners in order around the edge, for ribbons, gradients and odd shapes. Without a
    /// region it is filled with the corner colors.
    pub fn quad(&mut self, region: Option<Region>, corners: [Corner; 4]) {
        let (texture, origin, bounds, paint) = match region {
            Some(region) if region.is_empty() => return,
            Some(region) => (
                Some(region.picture(None)),
                Vec2::new(f32::from(region.area[0]), f32::from(region.area[1])),
                region.area,
                region.paint(),
            ),
            None => (None, Vec2::ZERO, [0; 4], paint::SOLID),
        };
        self.tape.quad(texture, |i| Vertex {
            at: corners[i].at.into(),
            texel: (origin + corners[i].texel).into(),
            bounds,
            color: corners[i].color.bytes(),
            paint,
        });
    }

    /// Records one line from the left end of `baseline` in scene units. Control
    /// characters, including newlines, are skipped. The scene keeps the font and
    /// glyph positions, so the source string can be dropped immediately.
    ///
    /// Use [`Font::measure`] to align it and [`Font::wrap`] to break it into lines.
    pub fn text(
        &mut self,
        font: &Font,
        text: &str,
        baseline: impl Into<Vec2>,
        size: f32,
        color: Color,
    ) {
        self.tape.text(font, text, baseline.into(), size, color);
    }

    /// Registers a tap or hold zone. A press can leave the zone and return for a tap.
    pub fn zone(&mut self, zone: Z, rect: Rect) {
        self.mark(zone, rect, false);
    }

    /// Registers a draggable zone. Moving more than eight window points from the
    /// press starts a drag, regardless of camera scale. Returning to the starting
    /// point does not restore tap recognition.
    pub fn drag_zone(&mut self, zone: Z, rect: Rect) {
        self.mark(zone, rect, true);
    }

    fn mark(&mut self, name: Z, rect: Rect, drags: bool) {
        let place = self.tape.place;
        let mut area =
            Rect::from_origin_size(place.point(rect.origin()), rect.size() * place.scale);
        if let Some(clip) = self.tape.clip(self.tape.clip) {
            let Some(visible) = area.intersection(&clip) else {
                return;
            };
            area = visible;
        }
        self.zones.push(Zone {
            name,
            area,
            drags,
            rank: (0, self.zones.len() as u32),
        });
    }

    /// Records pictures and zones under the same transform, clip and draw order.
    /// Opacity affects pictures only: even a fully faded group can receive touches.
    /// Returns what `record` returns.
    ///
    /// Groups nest: an inner group is placed, faded and clipped by the outer one as well.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub fn group<R>(&mut self, group: Group, record: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.tape.enter(&group);
        let first = self.zones.len();
        let result = record(self);
        self.tape.leave(outer, group.order);
        if self.zones.len() > first {
            self.rank(first, group.order);
        }
        result
    }

    /// Preserve the group's internal hit order when assigning its rank in the parent.
    // Avoid duplicating the sort in each monomorphization of `group`.
    #[inline(never)]
    fn rank(&mut self, first: usize, order: i32) {
        let zones = &mut self.zones[first..];
        if !zones.is_sorted_by_key(|zone| zone.rank) {
            zones.sort_unstable_by_key(|zone| zone.rank);
        }
        for (place, zone) in (first as u32..).zip(zones) {
            zone.rank = (order, place);
        }
    }
}

/// Determines how the renderer converts a run into batch data.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum RunKind {
    /// Sprites and shapes, ready to copy.
    Instances,
    /// Letters that become glyph instances once the scale is known.
    Text,
    /// Sprites with an effect and as many parameter sets.
    Effect(Effect),
    /// Groups of four vertices.
    Quads,
}

/// A run shares one texture, the original slot layout and any palette override.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) struct Picture {
    pub texture: TextureId,
    pub original: Option<Palette>,
    pub palette: Option<Palette>,
}

impl Region {
    fn picture(self, palette: Option<Palette>) -> Picture {
        Picture {
            texture: self.texture,
            original: self.original.map(|(id, _)| id),
            palette,
        }
    }

    fn paint(self) -> u32 {
        let flags = match self.original {
            None => 0,
            Some((_, Filter::Nearest)) => paint::INDEXED,
            Some((_, Filter::Linear)) => paint::INDEXED | paint::LINEAR,
        };
        paint::PICTURE | flags | u32::from(self.page) << paint::EXTRA
    }
}

/// Consecutive items that can share a draw call.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Run {
    pub kind: RunKind,
    pub texture: Option<Picture>,
    /// Clip ID for [`Tape::clip`]. Runs compare IDs rather than rectangles.
    pub clip: u32,
    pub order: i32,
    /// Breaks ties between equal orders, so sorting keeps the recording order.
    pub sequence: u32,
    /// First instance or quad.
    pub first: u32,
    pub count: u32,
    /// First parameter set of an effect.
    pub params: u32,
}

impl Run {
    /// Only instance runs of at least two blocks qualify for block culling.
    pub(crate) fn is_long(&self) -> bool {
        self.kind == RunKind::Instances && self.count as usize >= 2 * BLOCK
    }
}

/// Maps a group's units onto the scene's.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Place {
    scale: f32,
    offset: Vec2,
    opacity: f32,
}

impl Place {
    #[inline]
    fn point(&self, at: Vec2) -> Vec2 {
        at * self.scale + self.offset
    }

    #[inline]
    fn color(&self, color: [u8; 4]) -> [u8; 4] {
        if self.opacity >= 1.0 {
            return color;
        }
        self.fade(color)
    }

    // Keep opacity calculations off the common path for fully opaque groups.
    #[cold]
    fn fade(&self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        Color::rgba(r, g, b, a).faded(self.opacity).bytes()
    }
}

/// Identifies a recording until [`Scene::clear`]. Clones get distinct stamps because they
/// can append different items independently.
#[derive(Debug)]
struct Stamp(u64);

impl Stamp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Clone for Stamp {
    fn clone(&self) -> Self {
        Self::new()
    }
}

/// Cache key for a tape's draw commands. Items are append-only, but closing a group can
/// change draw order without changing item counts.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Edition {
    stamp: u64,
    moves: u32,
    instances: usize,
    vertices: usize,
}

/// Number of consecutive instances that share a visibility test.
pub(crate) const BLOCK: usize = 64;

/// Scene drawing commands, independent of touch zones.
#[derive(Clone, Debug)]
pub(crate) struct Tape {
    stamp: Stamp,
    /// Increments when closing a group sorts its runs or assigns a nonzero order.
    moves: u32,
    pub instances: Vec<Instance>,
    /// Conservative bounds for each full block at measurement time: `[right, bottom, -left, -top]`.
    /// Appending instances cannot change a full block. The renderer skips visibility tests for
    /// blocks added after measurement.
    pub bounds: OnceLock<Vec<Vec4>>,
    pub vertices: Vec<Vertex>,
    pub params: Vec<[f32; 4]>,
    pub fonts: Vec<Font>,
    clips: Vec<Rect>,
    pub runs: Vec<Run>,
    /// Whether the outermost runs still need sorting.
    pub unsorted: bool,
    /// Runs before this one belong to other groups and may not grow.
    floor: usize,
    place: Place,
    clip: u32,
}

/// Parent state to restore when a group ends.
pub(crate) struct Outer {
    place: Place,
    /// Parent clip ID, saved only when the group specifies a clip.
    clip: Option<u32>,
    floor: usize,
    first: usize,
    unsorted: bool,
}

impl Default for Tape {
    fn default() -> Self {
        Self {
            stamp: Stamp::new(),
            moves: 0,
            instances: Vec::new(),
            bounds: OnceLock::new(),
            vertices: Vec::new(),
            params: Vec::new(),
            fonts: Vec::new(),
            clips: Vec::new(),
            runs: Vec::new(),
            unsorted: false,
            floor: 0,
            place: Place {
                scale: 1.0,
                offset: Vec2::ZERO,
                opacity: 1.0,
            },
            clip: 0,
        }
    }
}

impl Tape {
    /// The clip rectangle with this number, counted from one. Zero stands for none.
    pub(crate) fn clip(&self, clip: u32) -> Option<Rect> {
        self.clips.get((clip as usize).wrapping_sub(1)).copied()
    }

    pub(crate) fn edition(&self) -> Edition {
        Edition {
            stamp: self.stamp.0,
            moves: self.moves,
            instances: self.instances.len(),
            vertices: self.vertices.len(),
        }
    }

    /// Returns rotation-independent block bounds once a scene is retained. An empty slice
    /// disables block culling. The result stays fixed until [`Scene::clear`], so a draw's
    /// cache key only needs to distinguish copies made with and without bounds.
    pub(crate) fn measure(&self) -> &[Vec4] {
        self.bounds.get_or_init(|| {
            if !self.runs.iter().any(Run::is_long) {
                return Vec::new();
            }
            let blocks = self.instances.chunks_exact(BLOCK);
            let bounds = blocks.map(|block| {
                block.iter().fold(Vec4::NEG_INFINITY, |all, item| {
                    let ([x, y], [w, h]) = (item.center, item.half);
                    // Keep the accumulator on the right so NaN coordinates don't erase prior bounds.
                    (Vec4::new(x, y, -x, -y) + (w.abs() + h.abs())).max(all)
                })
            });
            bounds.collect()
        })
    }

    fn clear(&mut self) {
        let mut empty = Self::default();
        std::mem::swap(&mut empty.instances, &mut self.instances);
        std::mem::swap(&mut empty.vertices, &mut self.vertices);
        std::mem::swap(&mut empty.params, &mut self.params);
        std::mem::swap(&mut empty.fonts, &mut self.fonts);
        std::mem::swap(&mut empty.clips, &mut self.clips);
        std::mem::swap(&mut empty.runs, &mut self.runs);
        empty.instances.clear();
        empty.vertices.clear();
        empty.params.clear();
        empty.fonts.clear();
        empty.clips.clear();
        empty.runs.clear();
        *self = empty;
    }

    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn sprite(&mut self, at: Vec2, sprite: &Sprite) {
        let mut half = sprite.size * 0.5;
        let mut center = at;
        if sprite.anchor != Vec2::splat(0.5) {
            let middle = (Vec2::splat(0.5) - sprite.anchor) * sprite.size;
            center += if sprite.angle == 0.0 {
                middle
            } else {
                Vec2::from_angle(sprite.angle).rotate(middle)
            };
        }
        if sprite.flip_x {
            half.x = -half.x;
        }
        if sprite.flip_y {
            half.y = -half.y;
        }
        let kind = match sprite.effect {
            None => RunKind::Instances,
            Some((effect, params)) => {
                self.params.push(params);
                RunKind::Effect(effect)
            }
        };
        self.push(
            kind,
            Some(sprite.region.picture(sprite.palette)),
            Instance {
                center: center.into(),
                half: half.into(),
                data: sprite.region.area,
                angle: sprite.angle,
                color: sprite.tint.bytes(),
                paint: sprite.region.paint(),
            },
        );
    }

    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn shape(&mut self, mut shape: Instance) {
        if self.place.opacity < 1.0 {
            // The last four bytes of the details are the border color. Rings leave them zero.
            let [b, a] = shape.data[3].to_le_bytes();
            let [_, _, b, a] = self.place.color([0, 0, b, a]);
            shape.data[3] = u16::from_le_bytes([b, a]);
        }
        self.push(RunKind::Instances, None, shape);
    }

    fn text(&mut self, font: &Font, text: &str, baseline: Vec2, size: f32, color: Color) {
        let slot = match self.fonts.iter().position(|known| known.same(font)) {
            Some(slot) => slot,
            None => {
                self.fonts.push(font.clone());
                self.fonts.len() - 1
            }
        };
        // Placed once for the whole line instead of letter by letter.
        let mut pen = self.place.point(baseline);
        let size = size * self.place.scale;
        let color = self.place.color(color.bytes());
        let first = self.instances.len();
        for glyph in font.glyphs(text) {
            let (advance, inked) = font.step(glyph);
            if inked {
                // Until the scale is known: `half` holds the font size, `data` names the glyph.
                self.instances.push(Instance {
                    center: pen.into(),
                    half: [size, 0.0],
                    data: [glyph, slot as u16, 0, 0],
                    angle: 0.0,
                    color,
                    paint: paint::GLYPH,
                });
            }
            pen.x += advance * size;
        }
        let count = self.instances.len() - first;
        if count > 0 {
            self.count(RunKind::Text, None, first);
            let last = self.runs.len() - 1;
            self.runs[last].count += count as u32 - 1;
        }
    }

    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn push(&mut self, kind: RunKind, texture: Option<Picture>, mut instance: Instance) {
        instance.center = self.place.point(instance.center.into()).into();
        instance.half = (Vec2::from(instance.half) * self.place.scale).into();
        instance.color = self.place.color(instance.color);
        self.count(kind, texture, self.instances.len());
        self.instances.push(instance);
    }

    /// Transforms four corners from group to scene units.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn quad(&mut self, texture: Option<Picture>, corner: impl Fn(usize) -> Vertex) {
        self.count(RunKind::Quads, texture, self.vertices.len() / 4);
        let place = self.place;
        let vertex = |i| {
            let corner = corner(i);
            Vertex {
                at: place.point(corner.at.into()).into(),
                color: place.color(corner.color),
                ..corner
            }
        };
        self.vertices
            .extend_from_slice(&[vertex(0), vertex(1), vertex(2), vertex(3)]);
    }

    /// A run can mix untextured items with items that share one texture. The first textured
    /// item determines the texture for the run.
    #[inline]
    fn count(&mut self, kind: RunKind, texture: Option<Picture>, first: usize) {
        if self.runs.len() > self.floor {
            let last = self.runs.len() - 1;
            let run = &mut self.runs[last];
            let fits = texture.is_none() || run.texture.is_none() || run.texture == texture;
            if run.kind == kind && fits {
                if run.texture.is_none() {
                    run.texture = texture;
                }
                run.count += 1;
                return;
            }
        }
        self.start(kind, texture, first);
    }

    #[cold]
    fn start(&mut self, kind: RunKind, texture: Option<Picture>, first: usize) {
        if self.runs.len() == self.runs.capacity() {
            return self.grow(kind, texture, first);
        }
        self.runs.push(Run {
            kind,
            texture,
            clip: self.clip,
            order: 0,
            sequence: self.runs.len() as u32,
            first: first as u32,
            count: 1,
            params: self.params.len().saturating_sub(1) as u32,
        });
    }

    // Avoid saving registers for allocation when the run buffer already has space.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, kind: RunKind, texture: Option<Picture>, first: usize) {
        self.runs.reserve(1);
        self.start(kind, texture, first);
    }

    // Keep one copy in debug builds so LLVM can attribute coverage across group callbacks.
    #[allow(clippy::inline_always)]
    #[cfg_attr(not(debug_assertions), inline(always))]
    fn enter(&mut self, group: &Group) -> Outer {
        let outer = Outer {
            place: self.place,
            clip: group.clip.map(|_| self.clip),
            floor: self.floor,
            first: self.runs.len(),
            unsorted: self.unsorted,
        };
        if let Some(clip) = &group.clip {
            self.narrow(clip);
        }
        let offset = group.around * (1.0 - group.scale) + group.offset;
        if offset != Vec2::ZERO {
            self.place.offset = self.place.point(offset);
        }
        self.place.scale *= group.scale;
        self.place.opacity *= group.opacity.clamp(0.0, 1.0);
        self.floor = self.runs.len();
        self.unsorted = false;
        outer
    }

    /// Converts the group's clip to scene units before intersecting it with the parent clip.
    fn narrow(&mut self, clip: &Rect) {
        let place = self.place;
        let clip = Rect::from_origin_size(place.point(clip.origin()), clip.size() * place.scale);
        let outer = self.clip(self.clip);
        // Disjoint clips must produce an empty rectangle, not `None` (no clipping).
        let clip = outer.map_or(clip, |outer| outer.intersection(&clip).unwrap_or_default());
        if outer != Some(clip) {
            if self.clips.last() != Some(&clip) {
                self.clips.push(clip);
            }
            self.clip = self.clips.len() as u32;
        }
    }

    fn leave(&mut self, outer: Outer, order: i32) {
        if self.unsorted {
            self.sort(outer.first);
        }
        if self.unsorted || order != 0 {
            self.moves = self.moves.wrapping_add(1);
            for run in &mut self.runs[outer.first..] {
                run.order = order;
            }
        }
        // The parent can extend the last run only if the group preserved order and clip.
        let mut ended = self.unsorted || order != 0;
        if let Some(clip) = outer.clip {
            ended |= self.clip != clip;
            self.clip = clip;
        }
        self.floor = if ended { self.runs.len() } else { outer.floor };
        self.unsorted = outer.unsorted || order != 0;
        self.place = outer.place;
    }

    /// Renumber sorted runs so a later parent sort preserves this group's internal order.
    #[cold]
    fn sort(&mut self, first: usize) {
        let runs = &mut self.runs[first..];
        runs.sort_unstable_by_key(|run| (run.order, run.sequence));
        for (sequence, run) in (first as u32..).zip(runs) {
            run.sequence = sequence;
        }
    }
}

//! Records drawing commands and named hit areas independently of the window and renderer.
//!
//! A scene owns its recording. References to atlas regions and targets do not keep the
//! underlying graphics resources alive.

use crate::atlas::TextureId;
use crate::font::Font;
use crate::gpu::{paint, Instance, Vertex};
use crate::shape::{line, stroke};
use crate::{Color, Effect, Group, Rect, Region, Shape, Sprite};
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
/// Drawing one that did not change costs next to nothing if it comes before those that did.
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

    /// Number of sprites, shapes, letters and quads recorded.
    pub fn len(&self) -> usize {
        self.tape.instances.len() + self.tape.vertices.len() / 4
    }

    /// Whether nothing visible is recorded.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Shows a picture at a position.
    // Inlined for good: a call would write the sprite to the stack in small parts and read it
    // back in larger ones, which stalls the processor for longer than recording takes.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub fn sprite(&mut self, at: impl Into<Vec2>, sprite: Sprite) {
        if !sprite.region.is_empty() {
            self.tape.sprite(at.into(), &sprite);
        }
    }

    /// Any [`Shape`]: circles, ellipses, polygons, rings, arcs and turned rectangles, filled or
    /// with a border.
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

    /// Straight strokes through `points` with joined corners. Closes when the last point equals
    /// the first.
    pub fn stroke(&mut self, points: &[Vec2], width: f32, color: Color) {
        // The exact bits, so thin strokes keep their width in tiny scene units.
        let bits = (width * 0.5 * self.tape.place.scale).to_bits();
        let bounds = [bits as u16, (bits >> 16) as u16, 0, 0];
        let scale = self.tape.place.scale;
        stroke(
            points,
            width,
            // Inlined for the same reason as `Scene::sprite`.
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
            Some(Region {
                texture,
                page,
                area,
            }) => (
                Some(texture),
                Vec2::new(f32::from(area[0]), f32::from(area[1])),
                area,
                paint::PICTURE | u32::from(page) << paint::EXTRA,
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

    /// One line of text, starting at `baseline`. Control characters are skipped.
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

    /// A place to tap or hold. Letting go inside is a tap, however far the finger wandered.
    pub fn zone(&mut self, zone: Z, rect: Rect) {
        self.mark(zone, rect, false);
    }

    /// A place that also drags. Moving further than a tap's slop turns the touch into a drag for
    /// good.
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

    /// Records inside a [`Group`], which moves, scales, fades, clips or reorders it as a whole.
    /// Pictures and zones change together. Returns what `record` returns.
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

    /// Sorts the zones of a group that ends and gives them the group's order. Kept apart, or
    /// every group in a game would bring along a sort of its own.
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

/// What a run of items needs from the GPU.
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

/// Consecutive items that can share a draw call.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Run {
    pub kind: RunKind,
    pub texture: Option<TextureId>,
    /// A number for [`Tape::clip`], so that comparing runs takes one comparison.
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
    /// Whether it is worth looking for parts that are out of view.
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

    // Kept apart, or the compiler fades every item before it looks whether to.
    #[cold]
    fn fade(&self, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        Color::rgba(r, g, b, a).faded(self.opacity).bytes()
    }
}

/// Belongs to one recording from one [`Scene::clear`] to the next. A copy gets its own, because
/// both can go on differently.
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

/// What a tape holds at one moment. Tapes only grow, so equal editions hold equal items.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Edition {
    stamp: u64,
    moves: u32,
    instances: usize,
    vertices: usize,
}

/// Instances that are drawn or left out together when a scene is larger than the view.
pub(crate) const BLOCK: usize = 64;

/// The visible part of a scene, whatever its zones are called.
#[derive(Clone, Debug)]
pub(crate) struct Tape {
    stamp: Stamp,
    /// How often a group that ended changed the order of what was there already.
    moves: u32,
    pub instances: Vec<Instance>,
    /// What each full block of [`BLOCK`] instances covers at any angle: its right and lower edge,
    /// then its left and upper edge negated. Known after [`Tape::measure`], and until the scene
    /// is cleared, because recorded items never change.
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

/// What a group puts back when it ends.
pub(crate) struct Outer {
    place: Place,
    /// What clipped the group's neighbors, if the group has a clip of its own.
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

    /// Finds the bounds of each block if the scene has long runs. Costs as much as copying it.
    pub(crate) fn measure(&self) {
        self.bounds.get_or_init(|| {
            if !self.runs.iter().any(Run::is_long) {
                return Vec::new();
            }
            let blocks = self.instances.chunks_exact(BLOCK);
            let bounds = blocks.map(|block| {
                block.iter().fold(Vec4::NEG_INFINITY, |all, item| {
                    let ([x, y], [w, h]) = (item.center, item.half);
                    // In this order an item that lies nowhere changes nothing.
                    (Vec4::new(x, y, -x, -y) + (w.abs() + h.abs())).max(all)
                })
            });
            bounds.collect()
        });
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
        let Region {
            texture,
            page,
            area,
        } = sprite.region;
        let kind = match sprite.effect {
            None => RunKind::Instances,
            Some((effect, params)) => {
                self.params.push(params);
                RunKind::Effect(effect)
            }
        };
        self.push(
            kind,
            Some(texture),
            Instance {
                center: center.into(),
                half: half.into(),
                data: area,
                angle: sprite.angle,
                color: sprite.tint.bytes(),
                paint: paint::PICTURE | u32::from(page) << paint::EXTRA,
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

    // Inlined for the same reason as `Scene::sprite`.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn push(&mut self, kind: RunKind, texture: Option<TextureId>, mut instance: Instance) {
        instance.center = self.place.point(instance.center.into()).into();
        instance.half = (Vec2::from(instance.half) * self.place.scale).into();
        instance.color = self.place.color(instance.color);
        self.count(kind, texture, self.instances.len());
        self.instances.push(instance);
    }

    /// Adds four corners in the group's units.
    // Inlined for the same reason as `Scene::sprite`.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn quad(&mut self, texture: Option<TextureId>, corner: impl Fn(usize) -> Vertex) {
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

    /// Adds one item to the last run, or starts a run when it needs different GPU state. Items
    /// without a picture join any run, and a run adopts the first picture it meets.
    #[inline]
    fn count(&mut self, kind: RunKind, texture: Option<TextureId>, first: usize) {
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
    fn start(&mut self, kind: RunKind, texture: Option<TextureId>, first: usize) {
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

    // Kept apart, or every new run would save the registers that only growing needs.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, kind: RunKind, texture: Option<TextureId>, first: usize) {
        self.runs.reserve(1);
        self.start(kind, texture, first);
    }

    #[allow(clippy::inline_always)]
    #[inline(always)]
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

    /// Clips to `clip`, in the units of the group around it, and to what clips that group.
    fn narrow(&mut self, clip: &Rect) {
        let place = self.place;
        let clip = Rect::from_origin_size(place.point(clip.origin()), clip.size() * place.scale);
        let outer = self.clip(self.clip);
        // Nothing in common leaves an empty rectangle, which hides everything.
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
        // The last run may go on in the outer group unless it was moved or drawn differently.
        let mut ended = self.unsorted || order != 0;
        if let Some(clip) = outer.clip {
            ended |= self.clip != clip;
            self.clip = clip;
        }
        self.floor = if ended { self.runs.len() } else { outer.floor };
        self.unsorted = outer.unsorted || order != 0;
        self.place = outer.place;
    }

    /// Sorts the runs of a group that ends. Kept apart, because few groups have groups inside
    /// that change the order.
    #[cold]
    fn sort(&mut self, first: usize) {
        let runs = &mut self.runs[first..];
        runs.sort_unstable_by_key(|run| (run.order, run.sequence));
        for (sequence, run) in (first as u32..).zip(runs) {
            run.sequence = sequence;
        }
    }
}

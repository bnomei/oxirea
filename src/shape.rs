//! Analytic shape outlines and joined strokes. The fragment shader evaluates each shape's
//! outline, so scaling a circle does not require additional line segments.

use crate::gpu::{paint, Instance};
use crate::Color;
use glam::Vec2;
use std::{f32::consts::PI, ops::Range};

/// Geometry and style for [`Scene::shape`](crate::Scene::shape). Sizes, border widths, and
/// corner radii use scene units. Supply the position when drawing.
///
/// # Examples
///
/// ```
/// use oxirea::prelude::*;
///
/// let gold = Color::hex(0xF2B84B);
/// let coin = Shape::circle(10.0, gold).with_border(2.0, Color::WHITE);
/// // A quarter of a dial, from twelve to three o'clock.
/// let progress = Shape::arc(20.0, 4.0, 0.0..0.25, gold);
/// // A clock hand that turns around its lower end.
/// let hand = Shape::rect((2.0, 18.0), gold).with_anchor((0.5, 1.0)).with_angle(0.4);
///
/// let mut scene = Scene::new();
/// for shape in [coin, progress, hand] {
///     scene.shape((40.0, 40.0), shape);
/// }
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Shape {
    /// The outline.
    pub form: Form,
    /// Width and height before rotation.
    pub size: Vec2,
    /// Color inside the border. [`Color::TRANSPARENT`] leaves only the border.
    pub color: Color,
    /// Inset border width. For [`Form::Arc`], this sets the thickness of the ring.
    pub border: f32,
    /// Color of the inset border. Rings and arcs use [`Self::color`] for the whole stroke.
    pub border_color: Color,
    /// Position and rotation pivot as a fraction of `size`. The default is the center.
    pub anchor: Vec2,
    /// Clockwise turn in radians.
    pub angle: f32,
}

/// The outline of a [`Shape`].
#[non_exhaustive]
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Form {
    /// A rectangle with rounded corners of this radius.
    Rect {
        /// Corner radius. Zero is sharp.
        corner: f32,
    },
    /// A circle or ellipse that fills the size.
    Ellipse,
    /// A regular polygon with one corner pointing up.
    Polygon {
        /// Number of corners, at least three.
        sides: u8,
    },
    /// Part of a ring with flat ends. Zero is twelve o'clock and one is a full clockwise turn.
    Arc {
        /// Start angle in clockwise turns.
        from: f32,
        /// End angle in clockwise turns.
        to: f32,
    },
}

impl Shape {
    #[inline]
    fn new(form: Form, size: Vec2, color: Color) -> Self {
        Self {
            form,
            size,
            color,
            border: 0.0,
            border_color: color,
            anchor: Vec2::splat(0.5),
            angle: 0.0,
        }
    }

    /// A rectangle with sharp corners.
    #[inline]
    pub fn rect(size: impl Into<Vec2>, color: Color) -> Self {
        Self::new(Form::Rect { corner: 0.0 }, size.into(), color)
    }

    /// A circle.
    #[inline]
    pub fn circle(radius: f32, color: Color) -> Self {
        Self::ellipse(Vec2::splat(radius * 2.0), color)
    }

    /// An ellipse of this full width and height.
    #[inline]
    pub fn ellipse(size: impl Into<Vec2>, color: Color) -> Self {
        Self::new(Form::Ellipse, size.into(), color)
    }

    /// A regular polygon whose corners lie on a circle, the first one at the top. Three sides
    /// make a triangle, four a diamond. Fewer than three count as three.
    #[inline]
    pub fn polygon(sides: u8, radius: f32, color: Color) -> Self {
        let form = Form::Polygon {
            sides: sides.max(3),
        };
        Self::new(form, Vec2::splat(radius * 2.0), color)
    }

    /// The outline of a circle. `width` lies inside `radius`.
    #[inline]
    pub fn ring(radius: f32, width: f32, color: Color) -> Self {
        Self::arc(radius, width, 0.0..1.0, color)
    }

    /// Sweeps clockwise in turns from twelve o'clock. Use `0.0..0.25` for the first
    /// quarter or `0.75..1.25` to cross twelve. The sweep is `end - start` clamped
    /// to one turn, so a decreasing range does not wrap.
    #[inline]
    pub fn arc(radius: f32, width: f32, turns: Range<f32>, color: Color) -> Self {
        let form = Form::Arc {
            from: turns.start,
            to: turns.end,
        };
        Self {
            border: width,
            ..Self::new(form, Vec2::splat(radius * 2.0), color)
        }
    }

    /// Rounds the corners of a rectangle. Other shapes ignore it.
    #[inline]
    pub fn with_corner(mut self, radius: f32) -> Self {
        if let Form::Rect { corner } = &mut self.form {
            *corner = radius;
        }
        self
    }

    /// Adds a border inside the outline. For rings and arcs this changes the stroke
    /// width only; the stroke keeps its original color.
    #[inline]
    pub fn with_border(self, width: f32, color: Color) -> Self {
        Self {
            border: width,
            border_color: color,
            ..self
        }
    }

    /// Changes which part sits on the position, from `(0, 0)` top left to `(1, 1)` bottom right.
    #[inline]
    pub fn with_anchor(self, anchor: impl Into<Vec2>) -> Self {
        Self {
            anchor: anchor.into(),
            ..self
        }
    }

    /// Rotates the shape clockwise in radians around its anchor.
    #[inline]
    pub fn with_angle(self, angle: f32) -> Self {
        Self { angle, ..self }
    }

    /// Packs the shape for the GPU, encoding border width and corner radius relative to size.
    // Force inlining so callers with a known form can eliminate the other match branches.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub(crate) fn instance(&self, at: Vec2) -> Instance {
        let half = self.size.abs() * 0.5;
        let mut center = at;
        if self.anchor != Vec2::splat(0.5) {
            let middle = (Vec2::splat(0.5) - self.anchor) * self.size;
            center += Vec2::from_angle(self.angle).rotate(middle);
        }
        let least = half.min_element();
        let [r, g, b, a] = self.border_color.bytes().map(u16::from);
        let border = |whole| [share(self.border, whole), r | g << 8, b | a << 8];
        let (data, paint) = match self.form {
            Form::Rect { corner } => {
                let [border, low, high] = border(least);
                let crisp = corner <= 0.0 && self.angle == 0.0;
                let flag = if crisp { paint::CRISP } else { 0 };
                (
                    [share(corner, least), border, low, high],
                    paint::RECT | flag,
                )
            }
            Form::Ellipse => {
                let [border, low, high] = border(least);
                ([0, border, low, high], paint::ELLIPSE)
            }
            Form::Polygon { sides } => {
                let inner = half.x * (PI / f32::from(sides)).cos();
                let [border, low, high] = border(inner);
                let sides = u32::from(sides) << paint::EXTRA;
                ([0, border, low, high], paint::POLYGON | sides)
            }
            Form::Arc { from, to } => {
                let sweep = to - from;
                let kind = if sweep >= 1.0 {
                    paint::RING
                } else {
                    paint::ARC
                };
                let start = share(from.rem_euclid(1.0), 1.0);
                (
                    [start, share(sweep, 1.0), share(self.border, half.x), 0],
                    kind,
                )
            }
        };
        Instance {
            center: center.into(),
            half: half.into(),
            data,
            angle: self.angle,
            color: self.color.bytes(),
            paint,
        }
    }
}

/// `part` of `whole` in steps of 1/65535, at most all of it.
#[inline]
fn share(part: f32, whole: f32) -> u16 {
    ((part / whole).clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// A straight stroke with flat ends. Upright and level lines get hard edges, like rectangles.
pub(crate) fn line(from: Vec2, to: Vec2, width: f32, color: Color) -> Instance {
    let along = to - from;
    let shape = if along.x == 0.0 || along.y == 0.0 {
        let across = Vec2::new(along.y, along.x).abs().normalize_or_zero();
        Shape::rect(along.abs() + across * width, color)
    } else {
        Shape::rect((along.length(), width), color).with_angle(along.to_angle())
    };
    shape.instance((from + to) * 0.5)
}

/// Longest corner of a stroke, as a multiple of its width. Sharper turns are cut off flat.
const LONGEST_CORNER: f32 = 4.0;

/// One corner of a stroke's quad: a point of the stroke, the way from there to its edge, and
/// which edge that is: 0 on the right, 1 in the middle, 2 on the left.
pub(crate) type Edge = (Vec2, Vec2, u32);

/// Splits a stroke into quads of even width. Neighboring segments share their corners, so thick
/// strokes have no notches. The stroke closes when the last point equals the first.
///
/// Each quad lists the left start, left end, right end and right start. A turn too sharp for a
/// pointed corner adds one flat quad instead.
pub(crate) fn stroke(points: &[Vec2], width: f32, mut quad: impl FnMut([Edge; 4])) {
    let half = width * 0.5;
    let mut segments = points
        .windows(2)
        .filter(|pair| pair[0] != pair[1])
        .map(|pair| {
            let side = (pair[1] - pair[0]).perp().normalize_or_zero();
            (pair[0], pair[1], side)
        });
    let Some(first) = segments.next() else {
        return;
    };
    let last = segments
        .clone()
        .next_back()
        .filter(|last| first.0 == last.1);
    let closed = last.map(|_| first);
    // Offset from a shared point to the corner on the left, unless it would stick out too far.
    let corner = |a: Vec2, b: Vec2| {
        let open = 1.0 + a.dot(b);
        (open * LONGEST_CORNER * LONGEST_CORNER >= 2.0).then(|| (a + b) / open * half)
    };
    let before = last.and_then(|last| corner(last.2, first.2));
    let mut start = before.unwrap_or(first.2 * half);
    let mut segment = Some(first);
    while let Some((from, to, side)) = segment {
        segment = segments.next();
        let next = segment.or(closed);
        let shared = next.and_then(|next| corner(side, next.2));
        let end = shared.unwrap_or(side * half);
        quad([
            (from, start, 2),
            (to, end, 2),
            (to, -end, 0),
            (from, -start, 0),
        ]);
        start = end;
        if let (None, Some(next)) = (shared, next) {
            start = next.2 * half;
            let outside = -side.perp_dot(next.2).signum();
            fill(to, end * outside, start * outside, &mut quad);
        }
    }
}

/// Fills the outer gap at a beveled join. Kept out of line for the uncommon sharp-turn case.
#[cold]
#[inline(never)]
fn fill(at: Vec2, end: Vec2, start: Vec2, quad: &mut impl FnMut([Edge; 4])) {
    let middle = (at, Vec2::ZERO, 1);
    quad([middle, (at, end, 2), (at, start, 0), middle]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strokes_share_corners_and_close() {
        let square = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
        ]
        .map(Vec2::from);
        let quads = |points: &[Vec2]| {
            let mut quads = Vec::new();
            stroke(points, 2.0, |quad| {
                quads.push(quad.map(|(at, by, _)| at + by))
            });
            quads
        };
        assert!(quads(&square[..1]).is_empty());
        assert!(quads(&[Vec2::ONE, Vec2::ONE]).is_empty());
        let quads = quads(&square);
        assert_eq!(quads.len(), 4);
        for (i, quad) in quads.iter().enumerate() {
            let next = quads[(i + 1) % 4];
            assert!(quad[1].distance(next[0]) < 1e-5 && quad[2].distance(next[3]) < 1e-5);
        }
        assert!(
            quads[0][3].distance(Vec2::new(-1.0, -1.0)) < 1e-5,
            "a full outer corner"
        );
    }

    #[test]
    fn strokes_keep_their_width_through_sharp_corners() {
        let covers = |points: &[Vec2], at: Vec2| {
            let mut hit = false;
            stroke(points, 8.0, |quad| {
                let [a, b, c, d] = quad.map(|(at, by, _)| at + by);
                for [p, q, r] in [[a, b, c], [a, c, d]] {
                    let sides = [(p, q), (q, r), (r, p)].map(|(s, e)| (e - s).perp_dot(at - s));
                    let area = (q - p).perp_dot(r - p);
                    hit |= area != 0.0 && sides.iter().all(|side| side * area >= 0.0);
                }
            });
            hit
        };
        // 45 degrees comes to a point; 4 degrees is cut off flat. Neither narrows on the way.
        let (open, tight) = (Vec2::from_angle(0.8), Vec2::from_angle(0.07));
        for (way, points) in [(open, true), (tight, false)] {
            let path = [Vec2::new(100.0, 0.0), Vec2::ZERO, way * 100.0];
            for along in [20.0, 50.0, 90.0] {
                assert!(
                    covers(&path, Vec2::new(along, -3.9)) && !covers(&path, Vec2::new(along, -4.1))
                );
                let (on, out) = (way * along, way.perp());
                assert!(covers(&path, on + out * 3.9) && !covers(&path, on + out * 4.1));
            }
            let tip = -(Vec2::X + way).normalize();
            assert_eq!(covers(&path, tip * 8.0), points);
            assert!(covers(&path, tip * 0.1), "no notch at the turn");
        }
    }

    #[test]
    fn details_keep_their_share_at_any_size() {
        let shape = |unit: f32| {
            Shape::rect((40.0 * unit, 20.0 * unit), Color::WHITE)
                .with_corner(5.0 * unit)
                .with_border(2.0 * unit, Color::rgba(1, 2, 3, 4))
                .instance(Vec2::ZERO)
        };
        let small = shape(0.01);
        assert_eq!(small.data, [32768, 13107, 0x0201, 0x0403]);
        assert_eq!(small.data, shape(1000.0).data);
        // More border than shape is all border, and nothing divides by an empty size.
        let full = Shape::rect((4.0, 4.0), Color::WHITE).with_border(9.0, Color::BLACK);
        assert_eq!(full.instance(Vec2::ZERO).data[1], 65535);
        assert_eq!(shape(0.0).data[..2], [0, 0]);
    }

    #[test]
    fn upright_lines_have_hard_edges_and_no_turn() {
        for (to, half) in [((7.0, 0.0), [3.5, 1.0]), ((0.0, -7.0), [1.0, 3.5])] {
            let line = line(Vec2::ZERO, to.into(), 2.0, Color::BLACK);
            assert_eq!((line.half, line.angle), (half, 0.0));
            assert_ne!(line.paint & paint::CRISP, 0);
        }
        let slant = line(Vec2::ONE, Vec2::new(4.0, 5.0), 2.0, Color::BLACK);
        assert_eq!((slant.half, slant.paint & paint::CRISP), ([2.5, 1.0], 0));
        assert_eq!(slant.center, [2.5, 3.0]);
    }
}

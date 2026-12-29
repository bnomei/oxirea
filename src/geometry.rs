//! Rectangles and cameras in a top-left-origin, y-down space.

use crate::{Effect, ScreenPalette};
use glam::Vec2;

/// An axis-aligned rectangle with its origin at the top left.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Creates a rectangle from its top-left corner and size.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Creates a rectangle from its top-left corner and size vectors.
    #[inline]
    pub fn from_origin_size(origin: impl Into<Vec2>, size: impl Into<Vec2>) -> Self {
        let (origin, size) = (origin.into(), size.into());
        Self::new(origin.x, origin.y, size.x, size.y)
    }

    /// Creates a rectangle of `size` around `center`.
    #[inline]
    pub fn centered(center: impl Into<Vec2>, size: impl Into<Vec2>) -> Self {
        let (center, size) = (center.into(), size.into());
        Self::from_origin_size(center - size * 0.5, size)
    }

    /// Right edge.
    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge.
    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Top-left corner.
    #[inline]
    pub fn origin(&self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    /// Width and height.
    #[inline]
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.w, self.h)
    }

    /// Center point.
    #[inline]
    pub fn center(&self) -> Vec2 {
        self.origin() + self.size() * 0.5
    }

    /// Whether `point` lies inside. The right and bottom edges are outside, so
    /// adjacent rectangles never both contain a point.
    #[inline]
    pub fn contains(&self, point: impl Into<Vec2>) -> bool {
        let point = point.into();
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    /// The shared area, or `None` when the rectangles only touch or are apart.
    #[inline]
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = self.right().min(other.right()) - x;
        let h = self.bottom().min(other.bottom()) - y;
        (w > 0.0 && h > 0.0).then(|| Self::new(x, y, w, h))
    }

    /// Moves every edge inwards by `amount`. Size never drops below zero.
    #[inline]
    pub fn inset(&self, amount: f32) -> Self {
        Self::centered(
            self.center(),
            (self.size() - Vec2::splat(amount * 2.0)).max(Vec2::ZERO),
        )
    }

    /// This rectangle moved by `offset`.
    #[inline]
    pub fn translated(&self, offset: impl Into<Vec2>) -> Self {
        Self::from_origin_size(self.origin() + offset.into(), self.size())
    }
}

/// Maps a world rectangle onto part of a canvas and clips to it.
///
/// `viewport` uses the canvas's own units: points on the window, pixels on a
/// [`Target`](crate::Target). The two rectangles may differ in aspect ratio,
/// which stretches the world.
///
/// Consecutive draws through the same processed camera form one transparent layer.
/// Oxirea blends the scenes, runs the camera effect, then maps its colors before
/// compositing over earlier draws. The canvas clear and other cameras stay outside
/// the layer. A [window palette](crate::Graphics::set_screen_palette) runs last.
///
/// # Examples
///
/// ```
/// use oxirea::prelude::*;
///
/// // A world of 320 by 180 in the middle of a taller screen.
/// let screen = Rect::new(0.0, 0.0, 640.0, 480.0);
/// let camera = Camera::fit(Rect::new(0.0, 0.0, 320.0, 180.0), screen);
/// assert_eq!(camera.viewport, Rect::new(0.0, 60.0, 640.0, 360.0));
///
/// // Where in the world is the finger?
/// assert_eq!(camera.to_world((320.0, 240.0)), vec2(160.0, 90.0));
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Camera {
    /// World area to show.
    pub world: Rect,
    /// Canvas area to fill.
    pub viewport: Rect,
    /// Optional mapping of the finished view, after its effect.
    pub palette: Option<ScreenPalette>,
    /// Fragment effect and the four values it receives as `params`.
    pub effect: Option<(Effect, [f32; 4])>,
}

impl Camera {
    /// Shows `world` in `viewport`.
    pub const fn new(world: Rect, viewport: Rect) -> Self {
        Self {
            world,
            viewport,
            palette: None,
            effect: None,
        }
    }

    /// Maps just this view. A missing palette or ambiguous replacement keys skip
    /// the mapping. Transparent pixels let earlier layers show through.
    #[must_use]
    pub const fn with_palette(self, palette: ScreenPalette) -> Self {
        Self {
            palette: Some(palette),
            ..self
        }
    }

    /// Runs a [shader](crate::Graphics::load_effect) over the visible viewport.
    /// `picture(uv)` samples only this layer, `size` is its physical pixel size,
    /// and `params` can change each frame. Input coordinates are unaffected.
    ///
    /// # Split screen with a shared HUD
    ///
    /// Load the effect and palette once. Draw the same world in both halves,
    /// keeping its original colors on the left. On the right, dim the blended
    /// view before matching it to two inks. Changing `params.x` adjusts the
    /// brightness without editing the scene or recompiling the shader.
    ///
    /// ```
    /// use oxirea::prelude::*;
    ///
    /// fn load(g: &mut Graphics) -> Result<(Effect, Palette), GraphicsError> {
    ///     let dim = g.load_effect("dim", "vec4 effect(vec2 uv) {
    ///         vec4 p = picture(uv);
    ///         return vec4(p.rgb * params.x, p.a);
    ///     }")?;
    ///     let inks = g.create_palette(&[Color::BLACK, Color::WHITE])?;
    ///     Ok((dim, inks))
    /// }
    ///
    /// fn split(frame: &mut Frame<'_>, scene: &Scene, hud: &Scene, dim: Effect, inks: Palette) {
    ///     let half = frame.screen.size * vec2(0.5, 1.0);
    ///     let world = Rect::new(0., 0., 120., 120.);
    ///     let left = Camera::fit(world, Rect::from_origin_size(Vec2::ZERO, half));
    ///     let right = Camera::fit(world, Rect::from_origin_size((half.x, 0.), half))
    ///         .with_effect(dim, [0.4, 0., 0., 0.])
    ///         .with_palette(ScreenPalette::Nearest(inks));
    ///     let mut window = frame.graphics.window(Color::BLACK);
    ///     window.draw(scene, left);
    ///     window.draw(scene, right);
    ///     window.draw(hud, frame.screen.camera());
    /// }
    /// # #[cfg(feature = "testkit")]
    /// # {
    /// # let mut stage = oxirea::testkit::Stage::new(240., 120.).unwrap();
    /// # let (dim, inks) = load(stage.graphics()).unwrap();
    /// # let mut scene = Scene::new();
    /// # scene.panel(Rect::new(0., 0., 120., 120.), 0., Color::WHITE);
    /// # let mut hud = Scene::new();
    /// # hud.panel(Rect::new(110., 0., 20., 20.), 0., Color::hex(0xff0000));
    /// # stage.frame(0., &mut |f| { split(f, &scene, &hud, dim, inks); Flow::Wait });
    /// # let image = stage.picture().unwrap();
    /// # assert_eq!(image.pixel(60, 60), Some(Color::WHITE));
    /// # assert_eq!(image.pixel(180, 60), Some(Color::BLACK));
    /// # assert_eq!(image.pixel(125, 10), Some(Color::hex(0xff0000)));
    /// # }
    /// ```
    ///
    /// The HUD uses a plain camera so it keeps its colors. A window-wide
    /// [screen palette](crate::Graphics::set_screen_palette) would affect it too.
    #[must_use]
    pub const fn with_effect(self, effect: Effect, params: [f32; 4]) -> Self {
        Self {
            effect: Some((effect, params)),
            ..self
        }
    }

    /// Centers the largest view of `world` that fits in `area` without stretching.
    /// Use positive world dimensions. Any leftover bars lie outside the viewport.
    pub fn fit(world: Rect, area: Rect) -> Self {
        let scale = (area.size() / world.size()).min_element();
        Self::new(world, Rect::centered(area.center(), world.size() * scale))
    }

    /// Converts a canvas position, such as a pointer, to world coordinates.
    ///
    /// Positions outside the viewport map beyond the world edges. Check
    /// `camera.viewport.contains(point)` first to ignore taps in letterbox bars.
    /// Every position maps to the world's origin while the viewport is empty, as in a
    /// minimized window.
    #[inline]
    pub fn to_world(&self, point: impl Into<Vec2>) -> Vec2 {
        if self.viewport.w <= 0.0 || self.viewport.h <= 0.0 {
            return self.world.origin();
        }
        let unit = (point.into() - self.viewport.origin()) / self.viewport.size();
        self.world.origin() + unit * self.world.size()
    }

    /// Converts a world position to window points or target pixels without clipping.
    /// Both world dimensions must be nonzero for a finite result.
    #[inline]
    pub fn to_canvas(&self, point: impl Into<Vec2>) -> Vec2 {
        let unit = (point.into() - self.world.origin()) / self.world.size();
        self.viewport.origin() + unit * self.viewport.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_rectangles_split_their_shared_edge() {
        let (left, right) = (Rect::new(0.0, 0.0, 4.0, 2.0), Rect::new(4.0, 0.0, 4.0, 2.0));
        assert!(!left.contains((4.0, 1.0)));
        assert!(right.contains((4.0, 1.0)));
        assert_eq!(left.intersection(&right), None);
    }

    #[test]
    fn inset_collapses_to_the_center() {
        let rect = Rect::new(10.0, 20.0, 6.0, 40.0).inset(5.0);
        assert_eq!(rect, Rect::new(13.0, 25.0, 0.0, 30.0));
    }

    #[test]
    fn translating_moves_without_resizing() {
        let rect = Rect::new(10.0, 20.0, 6.0, 40.0).translated((-3.0, 0.5));
        assert_eq!(rect, Rect::new(7.0, 20.5, 6.0, 40.0));
    }

    #[test]
    fn camera_round_trips_with_unequal_scales() {
        let camera = Camera::new(
            Rect::new(-10.0, 5.0, 20.0, 50.0),
            Rect::new(100.0, 40.0, 200.0, 100.0),
        );
        assert_eq!(camera.to_canvas((-10.0, 5.0)), Vec2::new(100.0, 40.0));
        assert_eq!(camera.to_canvas((0.0, 55.0)), Vec2::new(200.0, 140.0));
        assert_eq!(camera.to_world((200.0, 140.0)), Vec2::new(0.0, 55.0));
        let minimized = Camera::new(camera.world, Rect::default());
        assert_eq!(minimized.to_world((5.0, 5.0)), Vec2::new(-10.0, 5.0));
    }

    #[test]
    fn fit_centers_the_longer_side() {
        let camera = Camera::fit(
            Rect::new(5.0, 5.0, 10.0, 10.0),
            Rect::new(0.0, 20.0, 40.0, 30.0),
        );
        assert_eq!(camera.viewport, Rect::new(5.0, 20.0, 30.0, 30.0));
    }
}

//! Sprites, shader effects, and group transforms for recorded scenes.

use crate::{Color, Palette, Rect, Region};
use glam::Vec2;

/// A shader handle local to the graphics context that loaded it.
/// Call [`Graphics::load_effect`](crate::Graphics::load_effect) separately in each game
/// or test stage. Reusing the handle across contexts can select an unrelated shader
/// or panic during rendering.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Effect(pub(crate) u32);

/// A textured image with a local transform and optional effect. Supply its position to
/// [`Scene::sprite`](crate::Scene::sprite).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Sprite {
    /// Source rectangle in an atlas, render target or dynamic texture.
    pub region: Region,
    /// Width and height in scene units before rotation.
    pub size: Vec2,
    /// Position and rotation pivot as a fraction of `size`. The default is the center.
    pub anchor: Vec2,
    /// Clockwise turn in radians.
    pub angle: f32,
    /// Multiplies every pixel. [`Color::WHITE`] leaves the picture as it is.
    pub tint: Color,
    /// Mirrors left and right.
    pub flip_x: bool,
    /// Mirrors top and bottom.
    pub flip_y: bool,
    /// Override for the region's original palette. `None` draws the original colors.
    pub palette: Option<Palette>,
    /// Fragment effect and the four values it receives as `params`.
    pub effect: Option<(Effect, [f32; 4])>,
}

impl Sprite {
    /// Shows `region` at its own size, centered on the position.
    #[inline]
    pub fn new(region: Region) -> Self {
        Self {
            region,
            size: region.size(),
            anchor: Vec2::splat(0.5),
            angle: 0.0,
            tint: Color::WHITE,
            flip_x: false,
            flip_y: false,
            palette: None,
            effect: None,
        }
    }

    /// Stretches the picture to this width and height.
    #[must_use]
    #[inline]
    pub fn with_size(self, size: impl Into<Vec2>) -> Self {
        let size = size.into();
        Self { size, ..self }
    }

    /// Changes which part sits on the position, from `(0, 0)` top left to `(1, 1)` bottom right.
    #[must_use]
    #[inline]
    pub fn with_anchor(self, anchor: impl Into<Vec2>) -> Self {
        let anchor = anchor.into();
        Self { anchor, ..self }
    }

    /// Rotates the sprite clockwise in radians around its anchor.
    #[must_use]
    #[inline]
    pub fn with_angle(self, angle: f32) -> Self {
        Self { angle, ..self }
    }

    /// Multiplies every pixel by `tint`.
    #[must_use]
    #[inline]
    pub fn with_tint(self, tint: Color) -> Self {
        Self { tint, ..self }
    }

    /// Resolves indexed texels before filtering, effects, tint and blending. The palette
    /// must have the region's original colors in the same order. A stale or incompatible
    /// binding draws nothing; [`Graphics::validate_palette`](crate::Graphics::validate_palette)
    /// checks the pair after loading.
    #[must_use]
    #[inline]
    pub fn with_palette(self, palette: Palette) -> Self {
        Self {
            palette: Some(palette),
            ..self
        }
    }

    /// Applies a [shader](crate::Graphics::load_effect) to this sprite before tinting.
    /// `picture(uv)` samples only the source region and `size` gives its dimensions
    /// in texels, even when the sprite is stretched.
    ///
    /// Pass changing values such as time in `params`. The scene copies them when you
    /// record the sprite. To animate a whole view, use
    /// [`Camera::with_effect`](crate::Camera::with_effect).
    #[must_use]
    #[inline]
    pub fn with_effect(self, effect: Effect, params: [f32; 4]) -> Self {
        let effect = Some((effect, params));
        Self { effect, ..self }
    }
}

/// Changes everything recorded inside [`Scene::group`](crate::Scene::group).
///
/// Colors fade one by one, so parts that overlap show through each other at half opacity.
///
/// # Examples
///
/// A list that scrolls behind its frame:
///
/// ```
/// use oxirea::prelude::*;
///
/// let (view, scrolled) = (Rect::new(0.0, 0.0, 200.0, 100.0), 30.0);
/// let list = Group {
///     offset: vec2(0.0, -scrolled),
///     clip: Some(view),
///     ..Group::default()
/// };
/// let mut scene = Scene::default();
/// scene.group(list, |scene| {
///     for row in 0..20u8 {
///         let area = Rect::new(0.0, 24.0 * f32::from(row), 200.0, 22.0);
///         scene.panel(area, 4.0, Color::hex(0x33415C));
///         scene.zone(row, area); // Touchable only where it shows.
///     }
/// });
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Group {
    /// Distance everything moves, after scaling.
    pub offset: Vec2,
    /// Size factor.
    pub scale: f32,
    /// The point that stays in place while scaling.
    pub around: Vec2,
    /// Multiplies each item's alpha by a factor clamped to `0.0..=1.0`. Zones stay active.
    pub opacity: f32,
    /// Hides everything outside, zones included. Does not move with `offset` or `scale`, so a
    /// list scrolls behind it.
    pub clip: Option<Rect>,
    /// Higher orders draw above lower ones and win overlapping presses. Ungrouped items
    /// have order zero. Ties keep recording order, and nested orders stay within the group.
    pub order: i32,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            offset: Vec2::ZERO,
            scale: 1.0,
            around: Vec2::ZERO,
            opacity: 1.0,
            clip: None,
            order: 0,
        }
    }
}

impl Group {
    /// A group that only changes the drawing order.
    #[inline]
    pub fn ordered(order: i32) -> Self {
        Self {
            order,
            ..Self::default()
        }
    }
}

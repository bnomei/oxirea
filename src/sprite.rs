//! Pictures and groups as plain values.
//!
//! Neither type borrows anything, so an ECS can keep them as components and a system can record
//! them without knowing about the window.

use crate::{Color, Rect, Region};
use glam::Vec2;

/// Names an effect compiled by [`Graphics::load_effect`](crate::Graphics::load_effect).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Effect(pub(crate) u32);

/// How a picture looks. Plain data without a position, so it can sit on an entity.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Sprite {
    /// The picture.
    pub region: Region,
    /// Full width and height before turning.
    pub size: Vec2,
    /// The part that sits on the given position and the point the sprite turns around, as a
    /// fraction of the size.
    pub anchor: Vec2,
    /// Clockwise turn in radians.
    pub angle: f32,
    /// Multiplies every pixel. [`Color::WHITE`] leaves the picture as it is.
    pub tint: Color,
    /// Mirrors left and right.
    pub flip_x: bool,
    /// Mirrors top and bottom.
    pub flip_y: bool,
    /// Runs on every pixel, with four numbers it can read as `params`.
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

    /// Turns the sprite clockwise around its anchor.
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

    /// Runs `effect` on every pixel.
    ///
    /// Pass whatever changes, such as time, in `params`. A frame that records the same values
    /// again is not painted again.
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
    /// Multiplies every alpha.
    pub opacity: f32,
    /// Hides everything outside, zones included. Does not move with `offset` or `scale`, so a
    /// list scrolls behind it.
    pub clip: Option<Rect>,
    /// Higher orders draw and touch above lower ones and above earlier recordings beside the
    /// group. Orders inside a group never mix with orders outside.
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

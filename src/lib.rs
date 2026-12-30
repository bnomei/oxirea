//! Window management, input, and 2D rendering for games on iOS, macOS, Linux, and the web.
//!
//! Call [`run`] on the main thread. The startup closure receives [`Graphics`] and returns a
//! callback that owns your game state. Each callback receives a [`Frame`] and returns a [`Flow`]
//! to schedule the next update. Oxirea uses Metal on Apple platforms, OpenGL ES on Linux,
//! and WebGL 2 in the experimental WebAssembly host.
//!
//! # Frame lifecycle
//!
//! 1. Read [`Input::events`] or call [`Touch::update`] to match presses to the previous frame's zones.
//! 2. Update the simulation. Call [`Touch::consume`] after a step reads the pending gestures.
//! 3. Record a [`Scene`] or reuse one. Draw interactive scenes with [`Touch::draw`] and other
//!    scenes with [`Canvas::draw`]. You can modify the scene as soon as either call returns.
//! 4. Return [`Flow::Continue`] to animate or [`Flow::Wait`] to wait for an event. Even with
//!    continuous updates, the renderer can skip repainting a surface whose recording still matches.
//!
//! | To do this | Start with |
//! | --- | --- |
//! | Open a window and pace frames | [`run`], [`Config`], [`Frame`], [`Flow`], [`Waker`] |
//! | Record pictures, shapes and text | [`Scene`], [`Sprite`], [`Shape`], [`Group`], [`Font`] |
//! | Draw or present a packed one-bit frame | [`monochrome::Monochrome`], [`monochrome::FramePresenter`] |
//! | Load images or update pixels | [`Image`], [`AtlasBuilder`], [`Region`], [`Graphics::load`], [`DynamicTexture`] |
//! | Swap sprite colors or limit a view or the finished frame | [`Palette`], [`Camera::with_palette`], [`ScreenPalette`] |
//! | Cache a backdrop or add a shader | [`Target`], [`Effect`], [`monotron`], [`Camera::with_effect`] |
//! | React to fingers, mouse and keys | [`Touch`], [`Gesture`], [`Feel`], [`Input`], [`Event`] |
//! | Test a game without a window | `testkit::Stage`, behind the `testkit` feature |
//!
//! # Coordinate systems
//!
//! The origin is at the top left and `y` increases downward. Window coordinates, pointer
//! positions, and [`Screen::safe_area`] use points. Images and target canvases use pixels.
//! [`Screen::scale`] gives pixels per point. Use [`Camera::to_world`] to convert a position on
//! the window canvas to scene coordinates.
//!
//! Angles increase clockwise. Sprite and shape rotations use radians, [`Shape::arc`] takes
//! turns from twelve o'clock, and [`monochrome`] rotations use degrees. [`Color`] stores
//! sRGB bytes with straight alpha.
//!
//! # Examples and testing
//!
//! Start with the window example in [`run`], then choose a rendering path:
//!
//! - [Draw directly into one-bit pixels](monochrome) or [fit a fixed display](monochrome::DisplayConfig).
//! - [Animate a sprite's colors](Palette) or [limit the whole window](ScreenPalette).
//! - [Split the screen between cameras with different effects](Camera::with_effect).
//! - [Replace RGBA pixels in a retained scene](DynamicTexture).
//!
//! Enable `testkit` for the `examples` lessons and `testkit::Stage`. A blind stage drives the
//! frame callback without a graphics device. An offscreen stage uses the platform renderer for
//! pixel assertions.
//!
//! # Public API boundary
//!
//! Use [`Scene`], [`Sprite`], and [`Shape`] to describe what to render. The backend traits,
//! platform event loops, and packed command format are private implementation details:
//!
//! ```compile_fail,E0603
//! use oxirea::gpu::Backend;
//! ```
//!
//! ```compile_fail,E0603
//! use oxirea::platform::run;
//! ```
//!
//! ```compile_fail,E0616
//! let scene = oxirea::Scene::new();
//! let packed = &scene.tape;
//! ```

#![deny(unsafe_code, unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

mod atlas;
mod color;
#[cfg(feature = "testkit")]
pub mod examples;
mod font;
mod geometry;
mod gpu;
mod graphics;
mod host;
mod image;
mod input;
pub mod monochrome;
pub mod monotron;
mod platform;
pub mod prelude;
mod scene;
mod shape;
mod sprite;
#[cfg(feature = "testkit")]
pub mod testkit;
mod touch;

pub use atlas::{Atlas, AtlasBuilder, AtlasError, Region};
pub use color::Color;
pub use font::{Font, FontError, TextMetrics};
pub use geometry::{Camera, Rect};
pub use gpu::Filter;
pub use graphics::palette::{Palette, ScreenPalette};
pub use graphics::{Canvas, DynamicTexture, Graphics, GraphicsError, Target};
pub use host::{run, Config, Flow, Frame, Host, RunError, Screen, StartError, Time, Waker};
pub use image::{Image, ImageError};
pub use input::{Event, Input, Key, Modifiers, MouseButton, Pointer, PointerId, PointerPhase};
pub use scene::{Corner, Scene};
pub use shape::{Form, Shape};
pub use sprite::{Effect, Group, Sprite};
pub use touch::{Feel, Gesture, GestureKind, Touch};

pub use glam::{vec2, Vec2};

/// Compiles the quickstart and runs the headless guide when its feature is enabled.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
#[cfg_attr(feature = "testkit", doc = include_str!("../docs/guides/test-a-frame.md"))]
struct Readme;

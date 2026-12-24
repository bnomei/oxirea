//! A small 2D window, input and drawing host for games on iOS, macOS and Linux.
//!
//! [`run`] opens a window and calls the game once per frame. The game reads [`Input`], records
//! what it shows into a [`Scene`], draws the scene through a [`Camera`] and answers with a
//! [`Flow`]: go on, rest or end. [`Graphics`] paints with Metal on Apple systems and with OpenGL
//! ES on Linux, and only when the recording changed.
//!
//! # The way of a frame
//!
//! ```text
//! events ─► Input ─► Touch ─► game rules ─► Scene ─► Canvas ─► Metal or OpenGL ES
//!                      ▲                      │
//!                      └── zones shown before ┘
//! ```
//!
//! | To do this | Start with |
//! | --- | --- |
//! | Open a window and pace frames | [`run`], [`Config`], [`Frame`], [`Flow`], [`Waker`] |
//! | Record pictures, shapes and text | [`Scene`], [`Sprite`], [`Shape`], [`Group`], [`Font`] |
//! | Load art, or paint it in code | [`Image`], [`AtlasBuilder`], [`Region`], [`Graphics::load`] |
//! | Cache a backdrop or add a shader | [`Target`], [`Effect`] |
//! | React to fingers, mouse and keys | [`Touch`], [`Gesture`], [`Feel`], [`Input`], [`Event`] |
//! | Test a game without a window | `testkit::Stage`, behind the `testkit` feature |
//!
//! # Units
//!
//! The origin is at the top left and `y` grows downwards. The window, pointers and
//! [`Screen::safe_area`] are measured in points, pictures and targets in pixels. Scene units mean
//! whatever the [`Camera`] makes of them. Angles are clockwise radians, colors are sRGB bytes
//! with straight alpha.
//!
//! # Learn by example
//!
//! The `examples` module is an ordered path of short lessons that run as doctests, from a first
//! frame to effects. It is part of the documentation and of builds with the `testkit` feature.
//!
//! # Privacy boundary
//!
//! [`Scene`], [`Sprite`] and [`Shape`] are plain data, but their packed form is not public.
//! Neither are the graphics backends and the window code, so they can change without breaking a
//! game:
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
pub use graphics::{Canvas, Graphics, GraphicsError, Target};
pub use host::{run, Config, Flow, Frame, Host, RunError, Screen, StartError, Time, Waker};
pub use image::{Image, ImageError};
pub use input::{Event, Input, Key, Modifiers, MouseButton, Pointer, PointerId, PointerPhase};
pub use scene::{Corner, Scene};
pub use shape::{Form, Shape};
pub use sprite::{Effect, Group, Sprite};
pub use touch::{Feel, Gesture, GestureKind, Touch};

pub use glam::{vec2, Vec2};

/// Compiles the program in the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

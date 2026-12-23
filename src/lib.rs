//! Oxirea is a small 2D window, input and drawing host for games on iOS, macOS and Linux.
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

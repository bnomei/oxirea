//! Common window, input and scene types for `use oxirea::prelude::*`.
//! Import [`crate::monochrome`], [`crate::monotron`] and [`crate::DynamicTexture`]
//! separately when you need them.

pub use crate::{
    run, vec2, Atlas, AtlasBuilder, Camera, Canvas, Color, Config, Corner, Effect, Event, Feel,
    Filter, Flow, Font, Frame, Gesture, GestureKind, Graphics, GraphicsError, Group, Host, Image,
    Input, Key, MouseButton, Palette, PointerId, PointerPhase, Rect, Region, RunError, Scene,
    Screen, ScreenPalette, Shape, Sprite, StartError, Target, Time, Touch, Vec2, Waker,
};

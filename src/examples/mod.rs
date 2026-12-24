//! Learn scene recording, input handling and rendering through 13 executable lessons.
//!
//! Start at [`tier_a::a01_first_frame`] and follow the **Next** link at the end of each page.
//! Enable the `testkit` feature to use [`Stage`](crate::testkit::Stage). Most lessons use it to
//! call a frame closure without opening a window; the text lesson only records a scene.
//! `Stage::new` requires a graphics backend for pixel assertions. `Stage::blind` tests input
//! and rules without rendering. In a windowed game, return the frame closure from the startup
//! callback passed to [`run`](crate::run()).
//!
//! | Tier | What you learn |
//! | --- | --- |
//! | [`tier_a`] | Shapes, sprites, text and cameras |
//! | [`tier_b`] | Taps, drags, hold feedback and fixed-step input |
//! | [`tier_c`] | Frame scheduling, draw order, cached render targets and sprite effects |
//! | [`tier_d`] | Game rules, scene recording and a scripted input test |
//!
//! Oxirea renders scenes and reports input. Your application owns game rules, entities, audio
//! and saved games.

pub mod tier_a;
pub mod tier_b;
pub mod tier_c;
pub mod tier_d;

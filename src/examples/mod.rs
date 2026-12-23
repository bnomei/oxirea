//! Progressive, runnable lessons for learning Oxirea through its public API.
//!
//! Start with [`tier_a`] and follow each lesson's **Next** link. Every lesson is a doctest that
//! runs on a [`Stage`](crate::testkit::Stage), so it draws without a window. In a game the same
//! closure goes to [`run`](crate::run()).
//!
//! - [`tier_a`]: draw shapes, sprites and text, and look at them through a camera.
//! - [`tier_b`]: react to taps, drags and holds, also with a fixed step.
//! - [`tier_c`]: spend less, and add effects of your own.

pub mod tier_a;
pub mod tier_b;
pub mod tier_c;

//! Learn Oxirea through small, ordered, executable examples.
//!
//! Start at [`tier_a::a01_first_frame`] and follow the **Next** link at the end of each page.
//! Every lesson is a doctest that runs on a [`Stage`](crate::testkit::Stage), so it draws without
//! a window, and the code shown here is the code CI checks. In a game the same closure goes to
//! [`run`](crate::run()).
//!
//! | Tier | What you learn |
//! | --- | --- |
//! | [`tier_a`] | Shapes, sprites, text and cameras |
//! | [`tier_b`] | Taps, drags, holds and a game with a fixed step |
//! | [`tier_c`] | Resting, sorting, cached targets and effects |
//! | [`tier_d`] | A whole small game, and a test that plays it |
//!
//! Oxirea shows pictures and reports what the player did. Rules, entities, sound and saved games
//! stay yours.

pub mod tier_a;
pub mod tier_b;
pub mod tier_c;
pub mod tier_d;

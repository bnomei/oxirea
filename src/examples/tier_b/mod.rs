//! Match touch and primary mouse-button input to scene zones.
//!
//! After [Tier A](super::tier_a), follow [`b01_taps`], [`b02_drags`], [`b03_feel`] and
//! [`b04_fixed_step`]. Learn when to update input, read gestures and consume them.
//! Then continue to [Tier C](super::tier_c) for scheduling and rendering techniques.

pub mod b01_taps;
pub mod b02_drags;
pub mod b03_feel;
pub mod b04_fixed_step;

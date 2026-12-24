//! # C04 — Apply a sprite shader effect
//!
//! **Goal:** compile a sprite effect and control a white flash with per-sprite parameters.
//!
//! Define `vec4 effect(vec2 uv)` and sample the sprite with `picture(uv)`. Pass four parameters
//! through `Sprite::with_effect`; here `params.x` controls the blend from the sampled color to
//! white while preserving alpha. The assertions compare the original and affected sprites
//! and check the error returned for an invalid shader.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut stage = Stage::new(32.0, 32.0)?;
//! let mut atlas = AtlasBuilder::new(Filter::Nearest);
//! let blue = atlas.add(&Image::filled(8, 8, Color::rgb(0, 0, 200))?)?;
//! stage.graphics().load(atlas)?;
//!
//! // Turns white when hit. `params.x` runs from zero to one.
//! let flash = stage.graphics().load_effect("flash", "
//!     vec4 effect(vec2 uv) {
//!         vec4 color = picture(uv);
//!         return mix(color, vec4(color.a), params.x);
//!     }
//! ")?;
//!
//! let mut scene = Scene::new();
//! let body = Sprite::new(blue).with_size((16.0, 16.0));
//! scene.sprite((8.0, 16.0), body);
//! scene.sprite((24.0, 16.0), body.with_effect(flash, [1.0, 0.0, 0.0, 0.0]));
//! stage.frame(0.0, &mut |frame| {
//!     let camera = frame.screen.camera();
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::Wait
//! });
//! assert_eq!(stage.picture()?.pixel(8, 16), Some(Color::rgb(0, 0, 200)));
//! assert_eq!(stage.picture()?.pixel(24, 16), Some(Color::WHITE));
//!
//! let error = stage.graphics().load_effect("typo", "vec4 effect(vec2 uv) { return piture(uv); }");
//! assert!(matches!(error, Err(GraphicsError::Effect(text)) if text.contains("piture")));
//! # Ok(())
//! # }
//! ```
//!
//! Effects use the GLSL subset supported by both Metal and OpenGL, not arbitrary shader code.
//! Colors use premultiplied alpha. See [`Graphics::load_effect`](crate::Graphics::load_effect)
//! for the available inputs, source restrictions and compiler error behavior.
//!
//! **Next:** [`d01_whole_game`](crate::examples::tier_d::d01_whole_game).

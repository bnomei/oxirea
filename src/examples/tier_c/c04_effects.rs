//! # C04 — Write an effect
//!
//! **Goal:** change how a sprite is painted with a few lines of shader code.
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
//! The same source runs with Metal and OpenGL.
//! [`Graphics::load_effect`](crate::Graphics::load_effect) lists what it may use.
//!
//! **Next:** [`d01_whole_game`](crate::examples::tier_d::d01_whole_game).

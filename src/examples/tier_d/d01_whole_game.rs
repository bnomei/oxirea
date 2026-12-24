//! # D01 — Build a whole game and play it in a test
//!
//! **Goal:** separate game state, scene recording and input so a test can exercise player actions.
//!
//! Keep the falling-drop rules in `Rain`. Translate gestures into state changes in the frame
//! closure, then record the current state with `draw`. Fit the world into the screen's safe
//! area and convert pointer positions from window points to world coordinates.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! const WORLD: Rect = Rect::new(0.0, 0.0, 100.0, 100.0);
//!
//! #[derive(Copy, Clone, Debug, PartialEq)]
//! enum Zone { Lane, Again }
//!
//! /// The rules know nothing of windows, fingers or pictures.
//! struct Rain { bucket: f32, drop: Vec2, caught: u32, over: bool }
//!
//! impl Rain {
//!     fn new() -> Self {
//!         Self { bucket: 50.0, drop: vec2(70.0, 0.0), caught: 0, over: false }
//!     }
//!
//!     fn step(&mut self, delta: f32) {
//!         self.drop.y += 100.0 * delta;
//!         if self.drop.y < 90.0 {
//!             return;
//!         }
//!         if (self.drop.x - self.bucket).abs() < 10.0 {
//!             self.caught += 1;
//!             self.drop = vec2(30.0, 0.0);
//!         } else {
//!             self.over = true;
//!         }
//!     }
//! }
//!
//! fn draw(scene: &mut Scene<Zone>, rain: &Rain, touch: &Touch<Zone>) {
//!     scene.clear();
//!     scene.shape(rain.drop, Shape::circle(3.0, Color::hex(0x6FB7FF)));
//!     let bucket = Shape::rect((20.0, 8.0), Color::hex(0xC98B4B)).with_corner(2.0);
//!     scene.shape((rain.bucket, 94.0), bucket);
//!     scene.drag_zone(Zone::Lane, WORLD);
//!     if rain.over {
//!         let button = Rect::new(30.0, 40.0, 40.0, 20.0);
//!         let ground = Color::hex(0x33415C).mix(Color::WHITE, 0.2 * touch.feel(Zone::Again).press);
//!         scene.panel(button, 4.0, ground);
//!         scene.zone(Zone::Again, button); // Recorded last, so it lies above the lane.
//!     }
//! }
//!
//! let mut rain = Rain::new();
//! let (mut scene, mut touch) = (Scene::default(), Touch::default());
//! let mut game = |frame: &mut Frame<'_>, rain: &mut Rain| {
//!     let camera = Camera::fit(WORLD, frame.screen.safe_area);
//!     touch.update(frame.input, frame.time);
//!     for gesture in touch.gestures() {
//!         match (gesture.zone, gesture.kind) {
//!             (Zone::Lane, GestureKind::Press | GestureKind::Drag(_)) => {
//!                 rain.bucket = camera.to_world(gesture.at).x;
//!             }
//!             (Zone::Again, GestureKind::Tap) => *rain = Rain::new(),
//!             _ => {}
//!         }
//!     }
//!     touch.consume();
//!     if !rain.over {
//!         rain.step(frame.time.delta);
//!     }
//!     draw(&mut scene, rain, &touch);
//!     touch.draw(&mut frame.graphics.window(Color::hex(0x161B26)), &scene, camera);
//!     // The page that waits for a tap needs no frames, except while a finger is on it.
//!     if rain.over && !touch.moving() { Flow::Wait } else { Flow::Continue }
//! };
//!
//! // A test plays by touching what the screen shows, twice as large as the world.
//! let mut stage = Stage::blind(200.0, 200.0);
//! let mut play = |stage: &mut Stage, rain: &mut Rain, frames: u32| {
//!     let mut flow = Flow::Continue;
//!     for _ in 0..frames {
//!         flow = stage.frame(1.0 / 60.0, &mut |frame| game(frame, rain));
//!     }
//!     flow
//! };
//! play(&mut stage, &mut rain, 1);
//! stage.finger(PointerPhase::Down, (140.0, 100.0));
//! play(&mut stage, &mut rain, 60);
//! assert_eq!((rain.caught, rain.over), (1, false));
//!
//! // Nobody follows the next drop. The game ends and then rests.
//! stage.finger(PointerPhase::Up, (140.0, 100.0));
//! assert_eq!(play(&mut stage, &mut rain, 60), Flow::Wait);
//! assert!(rain.over);
//!
//! stage.tap((100.0, 100.0));
//! play(&mut stage, &mut rain, 1);
//! assert_eq!((rain.caught, rain.over), (0, false));
//! ```
//!
//! The test uses a blind stage at twice the world's size. It catches one drop, lets the next
//! drop end the game, checks `Flow::Wait` and taps the restart zone. This verifies input and
//! rules, not rendered pixels or host scheduling. While play continues, the example advances
//! rules with the frame delta. Use the [fixed-step pattern](crate::examples::tier_b::b04_fixed_step)
//! if your simulation needs a separate clock.
//!
//! `Rain` can be replaced by an ECS world or another state model. Your application owns it;
//! Oxirea receives the recorded scenes and input zones, not the rules themselves.
//!
//! You have completed the lesson path. Use the [crate documentation](crate) for the API
//! overview, or the repository's top-level `examples/` programs to run windowed applications.

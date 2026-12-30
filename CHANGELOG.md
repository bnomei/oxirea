# Changelog

## 0.4.0 — 2026-12-30

### Added

- Build a game for `wasm32-unknown-unknown` to run it in a browser with WebGL 2.
  This experimental platform uses the existing `oxirea::run` callback and needs no
  feature flag. [Build for the web](docs/guides/build-for-web.md) shows how to make
  the HTML page and run Pond locally.

### Upgrading from 0.3

Set `oxirea-for-games` to `0.4` in dependencies and dev-dependencies. Native games
need no code changes or browser tools.

## 0.3.2 — 2026-12-29

### Performance

- Monochrome polygon fills now keep up to eight edge crossings per scanline on the
  stack. Denser rows share a growable buffer for the duration of the fill. Both
  fill rules and clipping produce the same pixels as before.

## 0.3.1 — 2026-12-29

### Fixed

- Unchanged camera views stop repainting after the renderer starts skipping offscreen
  blocks in a retained scene. A changing HUD can still repaint over a cached camera layer.
- Removing an overlay reveals the scene immediately, even when the overlay filled the
  same batch with as many items as the renderer skipped.

## 0.3.0 — 2026-12-29

### Added

- Load `oxirea::monotron::{CRT, LCD, PRINT}` with `Graphics::load_effect` to give a
  camera or sprite curved scanlines, a four-shade handheld display or halftone ink.
  The shaders ship with the crate and need no feature flag or external files.
- Run `cargo run --locked --example displays` to switch between the original harbour
  and all three effects. The [showcase](README.md#rendering-examples) also compares
  palette swaps, color cycling and camera distortion.

### Upgrading from 0.2

Set `oxirea-for-games` to `0.3` in dependencies and dev-dependencies. Existing games
need no code changes. Rendering stays the same until you apply an effect.

## 0.2.0 — 2026-12-29

### Added

- Draw into a packed one-bit bitmap with `oxirea::monochrome`. Read pixels immediately,
  combine masked sprites, draw bitmap text and present at window size or a fixed resolution.
- Swap exact sprite colors, animate indexed slots or map a finished view to a palette
  with exact replacement, nearest sRGB or perceptual OKLab matching.
- Give each camera its own shader and palette. Draw a shared HUD outside the processed views.
- Update RGBA sprites with `DynamicTexture` and request desktop fullscreen with `Config::fullscreen`.

### Performance

- Composite one-bit spans in 32-pixel words and upload only the range of rows that changed
  when presenting upright frames.
- Share nearest-color lookup grids across views and reuse recorded geometry when only
  camera effects or palette colors change.

### Upgrading from 0.1

Set `oxirea-for-games` to `0.2` in both dependencies and dev-dependencies. `Camera` and
`Sprite` have new public fields. Replace `Camera { world, viewport }` with
`Camera::new(world, viewport)` or add `palette: None` and `effect: None`. For `Sprite`
literals, add `palette: None` or start with `Sprite::new(region)`. Existing constructor
calls keep their previous appearance.

## 0.1.2 — 2026-12-27

### Fixed

- On macOS, the window stays transparent until Metal finishes the first frame, avoiding a
  white flash at launch.

### Performance

- Reuse unchanged draws at the start of a canvas and skip offscreen blocks of sprites and
  shapes when panning across a retained scene.
- Reduce sorting and batching work for ordered groups, and upload only new glyphs when
  adding text to an existing glyph page.
- Reduce temporary allocations during PNG decoding and share compiled shader stages.

## 0.1.1 — 2026-12-24

### Fixed

- On iOS, connecting a noninteractive display can no longer take the game view or interrupt
  gameplay. Only the owning application scene forwards lifecycle events. When it disconnects,
  a new application scene can resume the same game without restarting it.

## 0.1.0 — 2026-12-24

First release of `oxirea-for-games`. Import the library as `oxirea`.

### Added

- `run` opens a window on macOS and Linux and fills the screen on iOS. `Flow` tells it when to
  draw next, and a `Waker` ends a rest from any thread.
- `Scene` records sprites, shapes, strokes, text and touch zones as plain data. Groups move,
  scale, fade, clip and sort what is recorded inside them.
- `Graphics` loads atlases, effects and offscreen targets, and paints a window or target only
  when its recording changed.
- `Touch` turns fingers and the mouse into presses, taps, holds, drags and drops.
- `testkit::Stage` plays a game without a window, with scripted input and pictures to compare.

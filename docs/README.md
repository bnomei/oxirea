# Oxirea documentation

[Build a clickable panel](../README.md#quickstart) or run the [tap counter](../examples/hello.rs)
from a checkout with `cargo run --locked --example hello`.

## Examples by task

Run `cargo run --locked --example displays` to compare the [Monotron shaders](../README.md#monotron-display-shaders).
See the [grid and camera settings](../src/monotron/mod.rs) and [frame costs](concepts/performance-model.md#monotron-frame-costs).
For [palette swaps, cycling, and camera distortion](../README.md#palettes-and-distortion), run
`cargo run --locked --example palettes`. The [shapes and pond examples](../README.md#shapes-and-sprites)
show the difference between animating geometry and changing sprite frames.

| Task | Example | API reference in source |
| --- | --- | --- |
| Draw a shape and check its color | [First frame](../src/examples/tier_a/a01_first_frame.rs) | [Scene](../src/scene.rs), [Shape](../src/shape.rs) |
| Pack images and draw a sprite | [Sprites](../src/examples/tier_a/a02_sprites.rs) | [AtlasBuilder](../src/atlas.rs), [Sprite](../src/sprite.rs) |
| Draw directly into packed pixels | [One-bit instrument panel](../examples/monochrome.rs) | [Display](../src/monochrome/mod.rs), [DisplayConfig and FramePresenter](../src/monochrome/presenter.rs) |
| Cycle colors and apply effects to separate views | [Palette flight](../examples/palettes.rs) | [Palette and ScreenPalette](../src/graphics/palette.rs), [Camera](../src/geometry.rs) |
| Measure and position a label | [Text](../src/examples/tier_a/a03_text.rs) | [Font](../src/font.rs) |
| Draw the world and HUD with separate cameras | [Cameras](../src/examples/tier_a/a04_cameras.rs) | [Camera](../src/geometry.rs) |
| Handle a tap or drag | [Taps](../src/examples/tier_b/b01_taps.rs), [Drags](../src/examples/tier_b/b02_drags.rs) | [Touch and Gesture](../src/touch.rs) |
| Show hold progress | [Feedback](../src/examples/tier_b/b03_feel.rs) | [Feel](../src/touch.rs) |
| Preserve input between simulation steps | [Fixed steps](../src/examples/tier_b/b04_fixed_step.rs) | [Input and Event](../src/input.rs) |
| Pause and resume frames | [Scheduling](../src/examples/tier_c/c01_resting.rs) | [Flow and Waker](../src/host.rs) |
| Sort overlapping objects | [Draw order](../src/examples/tier_c/c02_order.rs) | [Group](../src/sprite.rs) |
| Cache a layer or apply a shader | [Targets](../src/examples/tier_c/c03_targets.rs), [Effects](../src/examples/tier_c/c04_effects.rs) | [Graphics](../src/graphics.rs) |
| Test a game from start to restart | [Rain](../src/examples/tier_d/d01_whole_game.rs) | [Stage](../src/testkit.rs) |

## Integrate and test a game

- [Build for the web](guides/build-for-web.md) shows how to compile a game to WebAssembly,
  write its HTML page, and run it locally with WebGL 2.
- [Vision and scope](concepts/vision-and-scope.md) explains where game state lives, how zones
  track what players see, and how to connect Moirai or Wyrd.
- [Test a frame without a window](guides/test-a-frame.md) shows how to script input and choose
  between state and pixel assertions.
- [Performance model](concepts/performance-model.md) explains when Oxirea skips a repaint,
  what splits a draw call, and which benchmark measures each cost.

## Build the API reference

```bash
cargo doc --locked --no-deps --all-features --open
```

The `testkit` feature includes both `oxirea::examples` and `oxirea::testkit` in the reference.

## Check documentation changes

```bash
cargo test --doc --all-features --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --locked
cargo build --examples --locked
```

Rustdoc compiles the README program without opening a window and executes the lesson assertions.
On Linux, the pixel tests need EGL and OpenGL ES 3. The [CI workflow](../.github/workflows/ci.yml)
uses `libegl1`, `libgl1-mesa-dri`, and `libgles2` on Ubuntu.

### Native window tests

The [host harness](../tests/host/main.rs) runs only on Linux. It starts a separate X server and
drives the real window with scripted input. Follow the **Coverage** job in the CI workflow for
the Xorg dummy driver, input method, and locale setup. Then run:

```bash
cargo test --locked --all-features --test host
```

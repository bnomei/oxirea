# Oxirea

[![Crates.io Version](https://img.shields.io/crates/v/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![Crates.io Downloads](https://img.shields.io/crates/d/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![CI](https://github.com/bnomei/oxirea/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bnomei/oxirea/actions/workflows/ci.yml)
[![docs.rs](https://img.shields.io/docsrs/oxirea-for-games)](https://docs.rs/oxirea-for-games)
[![MSRV](https://img.shields.io/badge/MSRV-1.87-blue)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Discord](https://flat.badgen.net/badge/discord/bnomei?color=7289da&icon=discord&label)](https://discordapp.com/users/bnomei)
[![Buymecoffee](https://flat.badgen.net/badge/icon/donate?icon=buymeacoffee&color=FF813F&label)](https://www.buymeacoffee.com/bnomei)

Oxirea handles windows, input, and 2D rendering for Rust games. It uses Metal on iOS and macOS
and OpenGL ES on Linux. Your frame callback updates the game, draws a scene, and decides when
to run again. For example, return `Flow::Continue` during an animation and `Flow::Wait` once
the game needs another tap.

Draw a [one-bit game](#draw-into-a-one-bit-display), [animate a palette](#swap-colors-without-editing-an-image),
or [give each camera its own shader](#give-each-camera-its-own-look). Upgrading from 0.1?
See the [migration notes](CHANGELOG.md#upgrading-from-01) for `Camera` and `Sprite` literals.

## Quickstart

Use Rust 1.87 or later. The desktop example needs macOS 14 or later, or Linux with X11 or
XWayland, EGL, and OpenGL ES 3. For iOS, see [Run the examples](#run-the-examples).

### Add Oxirea to a new project

Install `oxirea-for-games` and import it as `oxirea`:

```bash
cargo new color-switch
cd color-switch
cargo add oxirea-for-games --rename oxirea
```

### Draw a panel that responds to a tap

Replace `src/main.rs` with this program. The panel and its touch zone use the same rectangle,
so they stay aligned when you resize the window.

```rust,no_run
use oxirea::prelude::*;

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Color switch", 400, 300), |_graphics| {
        let mut scene = Scene::default();
        let mut touch = Touch::default();
        let mut on = false;

        Ok(move |frame: &mut Frame<'_>| {
            touch.update(frame.input, frame.time);
            if touch.tapped("switch") {
                on = !on;
            }
            touch.consume();

            let panel = Rect::centered(frame.screen.bounds().center(), (160.0, 80.0));
            let color = if on { 0xF2B84B } else { 0x3D6FD9 };
            scene.clear();
            scene.panel(panel, 12.0, Color::hex(color));
            scene.zone("switch", panel);

            let mut window = frame.graphics.window(Color::BLACK);
            touch.draw(&mut window, &scene, frame.screen.camera());
            Flow::Wait
        })
    })
}
```

Run `cargo run`. Clicking the panel toggles its color. Clicks outside the panel have no effect.

### Draw into a one-bit display

[`oxirea::monochrome`](https://docs.rs/oxirea-for-games/0.2/oxirea/monochrome/) draws lines,
shapes, masked bitmaps and bitmap fonts directly into packed bits. You can read a pixel,
draw an XOR cursor over it and read it again in the same callback. Keep the display across frames.

| What your game needs | Start with |
| --- | --- |
| Follow both window dimensions in points | [`Monochrome::default()`](https://docs.rs/oxirea-for-games/0.2/oxirea/monochrome/struct.Monochrome.html). Resizing starts a black bitmap at the new size. |
| Keep a fixed logical resolution | [`DisplayConfig`](https://docs.rs/oxirea-for-games/0.2/oxirea/monochrome/struct.DisplayConfig.html). Set `size: Some([400, 240])` and `fit: PixelFit::Integer` for whole-pixel scaling with black borders. |
| Present an existing one-bit buffer | [`FramePresenter::present_in`](https://docs.rs/oxirea-for-games/0.2/oxirea/monochrome/struct.FramePresenter.html). Reserve space for controls and draw them on the returned canvas. |

Fixed displays also support `Native`, `Width`, `Contain`, `Cover` and `Stretch`, all with
nearest-neighbor sampling. `Config::fullscreen()` requests a fullscreen desktop window
independently of the game's resolution. Try the [one-bit instrument panel](examples/monochrome.rs).

For a full-color CPU framebuffer, use [`DynamicTexture`](https://docs.rs/oxirea-for-games/0.2/oxirea/struct.DynamicTexture.html)
to replace RGBA pixels without recording the sprite again.

### Swap colors without editing an image

To flash the sky red without changing a blue shirt, bind a [palette](https://docs.rs/oxirea-for-games/0.2/oxirea/struct.Palette.html)
to the sky sprite. `add_paletted` and `create_palette` take the same ordered list of 1–256
opaque RGB keys. `set_palette_color` always addresses the original color, even after a swap.
Use `rotate_palette` to animate a range, or [indexed slots](https://docs.rs/oxirea-for-games/0.2/oxirea/struct.AtlasBuilder.html#method.add_indexed)
to distinguish pixels that start out the same color. A two-slot palette can also recolor a
one-bit display without changing its bits.

To limit the finished window, including its background and HUD, pass a
[`ScreenPalette`](https://docs.rs/oxirea-for-games/0.2/oxirea/enum.ScreenPalette.html) to
[`set_screen_palette`](https://docs.rs/oxirea-for-games/0.2/oxirea/struct.Graphics.html#method.set_screen_palette).
`Replace` swaps exact matches after blending. `Nearest` chooses the
closest sRGB color and `NearestOklab` uses perceptual distance. Pass `None` to turn it off.

### Give each camera its own look

[Draw the same scene twice](https://docs.rs/oxirea-for-games/0.2/oxirea/struct.Camera.html#method.with_effect)
with different viewports. `Camera::with_effect` runs a shader over one view, then
`Camera::with_palette` maps its colors. Draw the HUD with a plain camera to keep it outside
both effects. The [palette demo](examples/palettes.rs) shows two views of the same coast
under moonlight and heat haze.

## How a frame works

`run` calls your startup closure once on the main thread. Load assets there and return a frame
closure that keeps your game state between calls.

```text
Input → Touch::update → game rules → Scene → Touch::draw → window
             ↑                                    │
             └──── zones for the next frame ───────┘
```

1. Read `Frame::input`. `Touch::update` matches new presses to the zones drawn last frame.
2. Apply the gestures to your game state. Call `Touch::consume` after the simulation reads them.
   If no [fixed step](src/examples/tier_b/b04_fixed_step.rs) runs this frame, leave them queued.
3. Record sprites, shapes, text, and zones in a `Scene`. Use `Touch::draw` for interactive
   scenes or `Canvas::draw` for visuals alone. Both use a `Camera` to map scene coordinates.
4. Return a `Flow`. Use `Continue` for animation, `Wait` for idle screens, or `WaitFor` for
   a deadline. A worker can request a frame through `Host::waker()`.

## Examples

The [documentation index](docs/README.md) groups examples by task.

| Tier | Start here | What you build |
| --- | --- | --- |
| A | [First frame](src/examples/tier_a/a01_first_frame.rs) | A scene with shapes, atlas sprites, text, and a camera |
| B | [Taps](src/examples/tier_b/b01_taps.rs) | Interactive zones with dragging, hold feedback, and fixed-step input |
| C | [Frame scheduling](src/examples/tier_c/c01_resting.rs) | Ordered layers, a cached backdrop, and a sprite effect |
| D | [Rain](src/examples/tier_d/d01_whole_game.rs) | A game and a test that catches a drop, loses, and restarts |

### Run the examples

From the repository root:

```bash
cargo run --locked --example hello      # Count taps on a button
cargo run --locked --example settings   # Drag sliders and hold a button
cargo run --locked --example shapes     # Compare shape and stroke rendering
cargo run --locked --example pond       # Combine a cached backdrop with a water shader
cargo run --locked --example monochrome # Draw one-bit shapes and bitmap text
cargo run --locked --example palettes   # Swap colors, then compare two camera effects
```

Oxirea supports iOS 14 and later. On an Apple silicon Mac with Xcode and rustup, boot an iOS 16+
simulator and run [`scripts/run_ios_example.sh pond`](scripts/run_ios_example.sh).

## Features

Oxirea enables no optional features by default. To enable `testkit` only for tests and examples,
add Oxirea under `[dev-dependencies]` in `Cargo.toml`:

```toml
[dev-dependencies]
oxirea = { package = "oxirea-for-games", version = "0.2", features = ["testkit"] }
```

`testkit` exposes the lessons and `testkit::Stage`. Use `Stage::blind` to test rules and input
without a graphics device. Use `Stage::new` to render offscreen and check pixels with
`Stage::picture`. See [Test a frame without a window](docs/guides/test-a-frame.md).

## Performance

`Flow::Wait` skips callbacks between events. Even with `Flow::Continue`, Oxirea can skip a
repaint when the recorded commands and sampled textures are unchanged. See the
[performance model](docs/concepts/performance-model.md) for batching, caching, and measurements.

## Development

Run these checks from the repository root. Pixel tests need a graphics backend such as Mesa on
Linux. The native window tests run separately and need [additional setup](docs/README.md#native-window-tests).

```bash
cargo test --all-features --locked
cargo build --examples --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --locked
```

## Reference

- [Documentation index](docs/README.md): find a lesson, API contract, or test command.
- [Crate overview](src/lib.rs): check coordinate systems and public exports.
- [Changelog](CHANGELOG.md): minor `0.x` releases may change the public API.

## License

Oxirea uses the [MIT license](LICENSE). The bundled Cantarell font uses the
[SIL Open Font License](assets/Cantarell-OFL.txt).

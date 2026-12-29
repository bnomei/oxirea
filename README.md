# Oxirea

[![Crates.io Version](https://img.shields.io/crates/v/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![Crates.io Downloads](https://img.shields.io/crates/d/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![CI](https://github.com/bnomei/oxirea/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bnomei/oxirea/actions/workflows/ci.yml)
[![docs.rs](https://img.shields.io/docsrs/oxirea-for-games)](https://docs.rs/oxirea-for-games)
[![MSRV](https://img.shields.io/badge/MSRV-1.87-blue)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Discord](https://flat.badgen.net/badge/discord/bnomei?color=7289da&icon=discord&label)](https://discordapp.com/users/bnomei)
[![Buymecoffee](https://flat.badgen.net/badge/icon/donate?icon=buymeacoffee&color=FF813F&label)](https://www.buymeacoffee.com/bnomei)

Oxirea handles windows, input, and 2D rendering for Rust games. Draw sprites, tile maps,
vector shapes, and text with Metal on iOS and macOS or OpenGL ES on Linux.

[Quickstart](#quickstart) · [Display shaders](#monotron-display-shaders) · [Shapes and sprites](#shapes-and-sprites) · [Palettes and distortion](#palettes-and-distortion) · [Run the examples](#run-the-examples)

![A gull flaps over a sailboat at sunset while a little sailor stands on the pier](docs/media/harbour.webp)

*Oxirea in action*

## Quickstart

Use Rust 1.87 or later. The desktop example needs macOS 14 or later, or Linux with X11 or
XWayland, EGL, and OpenGL ES 3. For iOS, see [Run the examples](#run-the-examples).

### Add Oxirea to a new project

Install `oxirea-for-games` and import it as `oxirea`:

```bash
cargo new color-switch
cd color-switch
cargo add oxirea-for-games \
    --rename oxirea
```

Monotron requires **Oxirea 0.3 or later**. If Cargo selects an older version, use the
Git tag instead of the last command:

```bash
cargo add oxirea-for-games --git \
    https://github.com/bnomei/oxirea \
    --tag v0.3.0 --rename oxirea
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

## Rendering examples

### Monotron display shaders

In the [harbour example](examples/displays/main.rs), click, tap, or press Space to switch
displays. One camera filters the coast, boat, and pier together, so the pattern continues
across tile edges. A plain camera draws the three red hearts afterward.

| Original | CRT |
| :---: | :---: |
| ![Unfiltered harbour](docs/media/plain.webp) | ![The pier curves towards the corners of a CRT](docs/media/crt.webp) |
| **LCD** | **Print** |
| ![Handheld LCD with a visible cell grid](docs/media/lcd.webp) | ![Offset inks on warm paper](docs/media/print.webp) |

The [Monotron shaders](src/monotron/mod.rs) need no feature flag or external files.
`CRT` curves the picture and adds scanlines. `LCD` dithers it into four green shades
before adding light and gaps between cells. `PRINT` lays down angled rows of ink dots.
Call `load` once in your startup closure and pass its `Effect` to `draw` each frame:

```rust
use oxirea::{monotron, prelude::*};

fn load(
    g: &mut Graphics,
) -> Result<Effect, GraphicsError> {
    g.load_effect("lcd", monotron::LCD)
}

fn draw(
    frame: &mut Frame<'_>,
    world: &Scene,
    hud: &Scene,
    lcd: Effect,
) {
    let grid =
        Rect::new(0., 0., 192., 112.);
    let area = frame.screen.bounds();
    let plain = Camera::fit(grid, area);
    let handheld = plain.with_effect(
        lcd, [grid.w, grid.h, 0., 0.],
    );

    let mut window = frame.graphics
        .window(Color::BLACK);
    window.draw(world, handheld);
    window.draw(hud, plain);
}
```

Pass the **game's pixel grid**. At 1152 × 672, the harbour's 192 × 112 grid gives each
LCD cell 6 × 6 pixels. With one cell per physical pixel (`[0.; 4]`), the gaps disappear.
Even a small grid shades every pixel in the viewport.
See [Monotron frame costs](docs/concepts/performance-model.md#monotron-frame-costs).

Draw the world with `plain` to switch off the extra pass. For one picture, use
`Sprite::with_effect` instead. Each sprite starts its own pattern, so applying it to
every tile separately can create seams. Effects never move touch zones.

### Shapes and sprites

| [Vector shapes](examples/shapes.rs) | [Pond](examples/pond.rs) |
| :---: | :---: |
| ![A filling arc, rotating shapes, a fading disc, and a moving stroke](docs/media/shapes.webp) | ![Fish turn towards a tap as light ripples over the stones](docs/media/pond.webp) |

The **shapes** example draws the arc, polygons, and stroke from coordinates. The wave is a
line through 60 moving points. In the **pond**, a [water shader](examples/water.glsl) bends
a cached picture of the stones. The 300 fish swim above it, each cycling through eight tail
poses. Tap in the running example to feed them.

### Palettes and distortion

The [palettes example](examples/palettes.rs) records the coast and both gliders once.
Watch the right glider, the reflection under the sun, then the outline of the sun itself.

| Palette swap | Palette cycle | Camera shader |
| :---: | :---: | :---: |
| ![The sky turns red and only the right glider changes paint](docs/media/sunset.webp) | ![Close-up of four blues cycling around a fixed gold reflection](docs/media/water.webp) | ![A wave bends both gliders, the sun and the sea](docs/media/wave.webp) |

- `set_palette_color` changes the sky and the right glider's paint. The left glider uses
  the same sprite with a separate palette, so its red stays red.
- `rotate_palette` shifts four blues every 125 ms in the water close-up. No pixels move.
  The gold reflection stays still because its color sits outside those four slots.
- `Camera::with_effect` runs a shader that samples each row a little to the left or right.
  The whole view bends while the palette stays fixed.

### Draw into a one-bit display

![A one-bit compass with white ticks, stars, and a needle on black](docs/media/monochrome.png)

The [observatory](examples/monochrome.rs) draws directly into one bit per pixel. Scroll to
turn the needle or tap to invert the display. The LCD shader above takes a full-color scene as input.

[`oxirea::monochrome`](https://docs.rs/oxirea-for-games/latest/oxirea/monochrome/) draws lines,
shapes, masked bitmaps and bitmap fonts directly into packed bits. You can read a pixel,
draw an XOR cursor over it and read it again in the same callback. Keep the display across frames.

| What your game needs | Start with |
| --- | --- |
| Follow both window dimensions in points | [`Monochrome::default()`](https://docs.rs/oxirea-for-games/latest/oxirea/monochrome/struct.Monochrome.html). Resizing starts a black bitmap at the new size. |
| Keep a fixed logical resolution | [`DisplayConfig`](https://docs.rs/oxirea-for-games/latest/oxirea/monochrome/struct.DisplayConfig.html). Set `size: Some([400, 240])` and `fit: PixelFit::Integer` for whole-pixel scaling with black borders. |
| Present an existing one-bit buffer | [`FramePresenter::present_in`](https://docs.rs/oxirea-for-games/latest/oxirea/monochrome/struct.FramePresenter.html). Reserve space for controls and draw them on the returned canvas. |

Fixed displays also support `Native`, `Width`, `Contain`, `Cover` and `Stretch`, all with
nearest-neighbor sampling. `Config::fullscreen()` requests a fullscreen desktop window
independently of the game's resolution.

For a full-color CPU framebuffer, use [`DynamicTexture`](https://docs.rs/oxirea-for-games/latest/oxirea/struct.DynamicTexture.html)
to replace RGBA pixels without recording the sprite again.

### Swap colors without editing an image

To flash the sky red without changing a blue shirt, bind a [palette](https://docs.rs/oxirea-for-games/latest/oxirea/struct.Palette.html)
to the sky sprite. `add_paletted` and `create_palette` take the same ordered list of 1–256
opaque RGB keys. `set_palette_color` always addresses the original color, even after a swap.
Use `rotate_palette` to animate a range, or [indexed slots](https://docs.rs/oxirea-for-games/latest/oxirea/struct.AtlasBuilder.html#method.add_indexed)
to distinguish pixels that start out the same color. A two-slot palette can also recolor a
one-bit display without changing its bits.

To limit the finished window, including its background and HUD, pass a
[`ScreenPalette`](https://docs.rs/oxirea-for-games/latest/oxirea/enum.ScreenPalette.html) to
[`set_screen_palette`](https://docs.rs/oxirea-for-games/latest/oxirea/struct.Graphics.html#method.set_screen_palette).
`Replace` swaps exact matches after blending. `Nearest` chooses the
closest sRGB color and `NearestOklab` uses perceptual distance. Pass `None` to turn it off.

### Give each camera its own look

![Two views of the same coast with cool moonlight on the left and warm haze on the right](docs/media/cameras.webp)

[Draw the same scene twice](https://docs.rs/oxirea-for-games/latest/oxirea/struct.Camera.html#method.with_effect)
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
cargo run --locked --example displays   # Tap to cycle through plain, CRT, LCD, and print
cargo run --locked --example palettes   # Compare swaps, cycling, distortion, and split views
cargo run --locked --example monochrome # Scroll to aim and tap to invert a one-bit display
```

Oxirea supports iOS 14 and later. On an Apple silicon Mac with Xcode and rustup, boot an iOS 16+
simulator and run [`scripts/run_ios_example.sh pond`](scripts/run_ios_example.sh).

## Features

Oxirea enables no optional features by default. To enable `testkit` only for tests and examples,
use the same version or Git source as your regular dependency. For version 0.3 from crates.io:

```toml
[dev-dependencies]
oxirea = { package = "oxirea-for-games", version = "0.3", features = ["testkit"] }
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
- [Upgrading from 0.1](CHANGELOG.md#upgrading-from-01): update `Camera` and `Sprite` literals.

## License

Oxirea uses the [MIT license](LICENSE). The bundled Cantarell font uses the
[SIL Open Font License](assets/Cantarell-OFL.txt).

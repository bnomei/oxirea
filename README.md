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

The [documentation index](docs/README.md) lists all 13 examples by task.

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
```

Oxirea supports iOS 14 and later. On an Apple silicon Mac with Xcode and rustup, boot an iOS 16+
simulator and run [`scripts/run_ios_example.sh pond`](scripts/run_ios_example.sh).

## Features

Oxirea enables no optional features by default. To enable `testkit` only for tests and examples,
add Oxirea under `[dev-dependencies]` in `Cargo.toml`:

```toml
[dev-dependencies]
oxirea = { package = "oxirea-for-games", version = "0.1", features = ["testkit"] }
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

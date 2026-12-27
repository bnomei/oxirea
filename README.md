# Oxirea

[![Crates.io Version](https://img.shields.io/crates/v/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![Crates.io Downloads](https://img.shields.io/crates/d/oxirea-for-games)](https://crates.io/crates/oxirea-for-games)
[![CI](https://github.com/bnomei/oxirea/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bnomei/oxirea/actions/workflows/ci.yml)
[![docs.rs](https://img.shields.io/docsrs/oxirea-for-games)](https://docs.rs/oxirea-for-games)
[![MSRV](https://img.shields.io/badge/MSRV-1.87-blue)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Discord](https://flat.badgen.net/badge/discord/bnomei?color=7289da&icon=discord&label)](https://discordapp.com/users/bnomei)
[![Buymecoffee](https://flat.badgen.net/badge/icon/donate?icon=buymeacoffee&color=FF813F&label)](https://www.buymeacoffee.com/bnomei)

Oxirea is a Rust library for 2D games on iOS, macOS, and Linux built to use almost no CPU
when nothing is happening. Your frame callback can run at the display refresh rate during play
and let the loop sleep on a static screen. Oxirea handles platform events and renders with Metal
on Apple platforms and OpenGL ES on Linux.

**Latest release:** [Oxirea 0.1.1](CHANGELOG.md) fixes iOS scene handling for external displays.
Minor `0.x` releases may change the public API. [CI](.github/workflows/ci.yml) runs the same
pixel tests on macOS and Linux and builds the examples for the iOS simulator.

**Near-zero idle CPU** · **Recorded scenes** · **Touch and mouse gestures** · **Headless tests**

## When Oxirea fits

Use Oxirea when you want idle screens to stop updating and drawing until something changes.
A puzzle game can animate a move at the display refresh rate, then sleep until the next tap.
You can also replay the move in a test without opening a window because the simulation stays
independent of the window and renderer.

Your game owns entities, rules, layout, audio, networking, and persistence. You can use plain
Rust structs, an ECS such as [Moirai](https://github.com/bnomei/moirai), or a signal graph such
as [Wyrd](https://github.com/bnomei/wyrd). Neither library is a dependency. See
[vision and scope](docs/concepts/vision-and-scope.md) for the integration boundaries.

## Quickstart

Use Rust 1.87 or later. The desktop example needs macOS 14 or later, or Linux with X11 or
XWayland, EGL, and OpenGL ES 3. For iOS, see [Run the examples](#run-the-examples).

### Add Oxirea to a new project

The Cargo package is `oxirea-for-games`. The Rust library is `oxirea`, so you import it with
`use oxirea::prelude::*;`. The `--rename` flag also keeps the dependency key short in `Cargo.toml`.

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

Run `cargo run`. Click the blue panel to turn it gold. Click outside it and the color stays
the same. Click the panel again to turn it blue. Between events, `Flow::Wait` lets Oxirea sleep
instead of running the callback every refresh.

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

## Learn through tiered examples

The 13 lessons in `oxirea::examples` run as doctests. From an Oxirea checkout, run
`cargo doc --no-deps --all-features --open` and open **examples** to follow the lessons in order.

| Tier | Start here | What you build |
| --- | --- | --- |
| A | [First frame](src/examples/tier_a/a01_first_frame.rs) | A scene with shapes, atlas sprites, text, and a camera |
| B | [Taps](src/examples/tier_b/b01_taps.rs) | Interactive zones with dragging, hold feedback, and fixed-step input |
| C | [Frame scheduling](src/examples/tier_c/c01_resting.rs) | Ordered layers, a cached backdrop, and a sprite effect |
| D | [Rain](src/examples/tier_d/d01_whole_game.rs) | A game and a test that catches a drop, loses, and restarts |

### Run the examples

From the repository root, run a program with a native window:

```bash
cargo run --locked --example hello      # Count taps on a button
cargo run --locked --example settings   # Drag sliders and hold a button
cargo run --locked --example shapes     # Compare shape and stroke rendering
cargo run --locked --example pond       # Combine a cached backdrop with a water shader
```

Oxirea supports iOS 14 and later. On an Apple silicon Mac with Xcode and rustup, boot an iOS 16+
simulator and run `scripts/run_ios_example.sh pond`. The [script](scripts/run_ios_example.sh)
builds, installs, and launches the app. It includes `UILaunchScreen` in the app's `Info.plist`
for full-screen layout.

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

### Static screens use almost no CPU

In three Macroquad-to-Oxirea 0.1.1 migrations, median idle process CPU use fell from
**468–985% to 0.0–1.5%**. Each median comes from three alternating Linux release runs with
Mesa software rendering. On this scale, 100% is one logical core. A reading of 0.0% means
the short sample registered no CPU use.

The Macroquad builds kept drawing while idle. The Oxirea builds let static screens wait for
input or a scheduled update instead of running a continuous frame loop. This measures the
savings from skipping idle frames under software rendering; it does not compare rendering at
matched frame rates or predict the same percentages on a hardware GPU.

### Moving sprites at 60 Hz

In a 1280 × 720 window at 60 Hz, the moving-sprite workload used **1.37 ms of process CPU time
per frame** for 10,000 sprites. This measures CPU use across the process, not GPU time or
elapsed time between frames.

| Moving sprites | Oxirea (Metal) | Macroquad (Metal) | Macroquad (OpenGL) |
| ---: | ---: | ---: | ---: |
| 1,000 | 1.11 ms | 1.55 ms | 2.08 ms |
| 10,000 | 1.37 ms | 4.08 ms | 4.17 ms |

These results come from an M4 MacBook Air running macOS 27.2, Rust 1.99, and Macroquad 0.4
with Miniquad 0.4.11. The [performance model](docs/concepts/performance-model.md) separates
this comparison from the repository benchmarks and explains batching and redraw costs.

## Development

Run these checks from the repository root. Pixel tests need a graphics backend such as Mesa on
Linux. The native window tests run separately and need [additional setup](docs/README.md#native-window-tests).

```bash
cargo test --all-features --locked
cargo build --examples --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --locked
```

## Reference and next steps

- [Documentation index](docs/README.md): find a lesson, API contract, or test command.
- [Crate overview](src/lib.rs): check coordinate systems and public exports.
- [Changelog](CHANGELOG.md): review API changes before updating your dependency.

## License

Oxirea uses the [MIT license](LICENSE). The bundled Cantarell font uses the
[SIL Open Font License](assets/Cantarell-OFL.txt).

# Oxirea

[![CI](https://img.shields.io/github/actions/workflow/status/bnomei/oxirea/ci.yml?branch=main&label=CI)](https://github.com/bnomei/oxirea/actions/workflows/ci.yml)
[![MSRV](https://img.shields.io/badge/MSRV-1.87-blue)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Oxirea opens a window, draws 2D scenes and tells a game what was touched. It uses Metal on iOS
and macOS and OpenGL ES on Linux, and it stays out of rules, sound and storage.

**Status:** Oxirea 0.1 is pre-1.0 and not published. Minor `0.x` releases may make breaking
public-API changes. CI runs the same pixel tests on Metal and OpenGL.

**iOS, macOS, Linux** · **one shader for every shape** · **no power while nothing changes** ·
**tests without a window**

## A whole game loop

```rust,no_run
use oxirea::prelude::*;

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Hello", 400, 300), |_graphics| {
        let (mut scene, mut touch) = (Scene::default(), Touch::default());
        let mut size = 40.0;
        Ok(move |frame: &mut Frame<'_>| {
            touch.update(frame.input, frame.time);
            if touch.tapped("ball") {
                size += 10.0;
            }
            touch.consume();

            let center = frame.screen.bounds().center();
            scene.clear();
            scene.shape(center, Shape::circle(size, Color::hex(0xF2B84B)));
            scene.zone("ball", Rect::centered(center, (size * 2.0, size * 2.0)));

            let camera = frame.screen.camera();
            touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
            Flow::Wait
        })
    })
}
```

`Flow::Wait` rests until the next touch, key or window change. A game that moves returns
`Flow::Continue`.

## The parts

| Part | What it does |
| --- | --- |
| `Scene` | Records sprites, shapes, text and touch zones. Plain data, so an ECS system can fill it. |
| `Group` | Moves, scales, fades, clips and sorts what is recorded inside it. |
| `Graphics` | Loads atlases, effects and offscreen targets, and draws scenes through a `Camera`. |
| `Touch` | Turns fingers and the mouse into press, tap, hold, drag, drop and cancel. |
| `Input` | Keys, typed text, pointers and scrolling, in the order they arrived. |
| `testkit::Stage` | Plays a game without a window, with scripted input and pictures to compare. |

Shapes cover rectangles, rounded rectangles, circles, ellipses, rings, arcs, polygons, triangles,
lines, strokes and blended quads. Borders, rings and curves stay one pixel sharp at any zoom.

## Performance

The same moving sprites in a 1280×720 window at 60 Hz, measured as the CPU time of the whole
process per frame:

| Sprites | Oxirea | Macroquad on Metal | Macroquad on OpenGL |
| --- | --- | --- | --- |
| 1,000 | 1.11 ms | 1.55 ms | 2.08 ms |
| 10,000 | 1.37 ms | 4.08 ms | 4.17 ms |

The program is 652 kB with Oxirea and 974 kB with Macroquad. From the benches in this repository:

| Work | Median |
| --- | --- |
| Record 10,000 sprites | 27 µs |
| Record 10,000 circles | 59 µs |
| Draw 10,000 recorded sprites, CPU only | 11 µs |
| The same in sorted groups | 139 µs |
| Find a tap among 5,000 zones | 13 µs |
| A menu frame in which nothing changed | 5 µs |

All on an M4 MacBook Air with macOS 27.2, Rust 1.99 and Macroquad 0.4 on Miniquad 0.4.11.

Three habits keep a game cheap:

- Pack pictures into one atlas. Sprites, shapes and text that follow each other then share a draw
  call, and `Group::ordered` sorts them without splitting it.
- Draw static backdrops into a target. Record it every frame; it is painted only when it changed.
- Return `Flow::Wait` from menus and turn-based screens.

## What Oxirea leaves to the game

Rules, sound, gamepads, storage, networking, layout and platform services such as StoreKit.
`Host::native_view` returns the `NSView` or `UIView` for sheets and forms.
[Moirai](https://github.com/bnomei/moirai) fits for entities and
[Wyrd](https://github.com/bnomei/wyrd) for logic graphs, but Oxirea depends on neither.

## Requirements

- Rust 1.87 or later
- macOS 14 or later, iOS 14 or later, or Linux with X11 or XWayland and OpenGL ES 3

An iOS app needs `UILaunchScreen` in its `Info.plist` to fill the screen.

## Learn by running

```bash
cargo run --release --example pond       # shaders, sprites painted at startup, a cached target
cargo run --release --example shapes     # every shape
cargo run --release --example settings   # sliders, a switch and a button to hold
scripts/run_ios_example.sh pond          # the same in a booted iOS simulator
```

The [`examples` module](src/examples/mod.rs) holds thirteen short lessons that run as doctests,
from a first frame to a whole small game that a test plays.

- [Vision and scope](docs/concepts/vision-and-scope.md): what belongs in Oxirea, what stays in the
  game, and how an ECS or a signal graph connects.
- [Performance model](docs/concepts/performance-model.md): what a frame costs, what splits a draw
  call, and how to measure.

## Development

```bash
cargo test --all-features                # pixel tests need a GPU or Mesa
cargo test --all-features --test host    # windows and input, on an X server of its own
cargo bench --all-features --bench scene # also canvas, touch, image and frame
```

## License

MIT. The test font in `assets` is Cantarell under the
[SIL Open Font License](assets/Cantarell-OFL.txt).

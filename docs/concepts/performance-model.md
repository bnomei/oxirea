# Performance model

| Situation | Reuse | Work that still runs |
| --- | --- | --- |
| A menu waits for input | Return `Flow::Wait` | The next event, window change, or wake request can trigger a frame |
| The camera moves over a static map | Keep the `Scene` and draw it with a new `Camera` | Copy commands, prepare batches, and render the new view |
| Actors move over a static map | Keep the map in a `Scene` of its own and draw it first | Prepare the actors' scene and render both |
| Actors move over a detailed backdrop | Draw the backdrop into a `Target` and show its region as a sprite | Prepare and compare the target recording, then sample it in the window |
| The simulation runs but nothing visible changes | Submit the same recording | Run the callback and compare recordings before skipping the repaint |

## Frame scheduling and repainting are independent

[Flow](../../src/host.rs) controls when the host calls the game again. Use `Continue` while
animating, `WaitFor` for a timed update, or `Wait` when input can drive the next change.
If a control recognizes a hold, keep requesting frames while `Touch::moving()` is true.
Otherwise a stationary finger may produce no event at the hold threshold.

[Graphics](../../src/graphics.rs) decides whether to repaint each surface. At the end of a
normal frame it processes targets in first-request order, then the window. It compares each
recording with the last valid one, including the clear color and versions of sampled textures.
It compares commands rather than reading pixels back from the GPU. A changed target can therefore
trigger a window repaint even when the sprite that displays it has not moved.

When draw order permits, draw a static map first and moving actors in a separate scene afterward.
Oxirea reuses recorded geometry from the start of a canvas until a scene, camera, or resource
generation changes. It rebuilds that draw and all subsequent draws.

Request a [cached target](../../src/examples/tier_c/c03_targets.rs) before any target that samples
it. Record its contents each frame you display it. The cache saves repeated rendering when the
contents match. For a few sprites, drawing them directly may cost less than another texture.

## Draw order determines which items batch together

`Canvas::draw` prepares adjacent items for a shared draw call when their camera transform,
clip rectangle, texture requirements, and rendering method agree. Oxirea preserves visual
order, so compatible items separated by an incompatible one cannot merge across it.

- Ordinary sprites, shapes, and text can share a batch. Shapes and text do not require a
  separate sprite atlas. All pages of one [atlas](../../src/atlas.rs) share a texture.
- Quads, triangles, and strokes use a separate batch type. A stroke between two ordinary
  sprites splits the sequence into three draws.
- Sprites with different palette handles need separate draws, even on the same atlas.
  Share a handle when the sprites should change colors together.
- Sprites using the same effect can batch together. Switching effects starts a new batch.

For example, a row of panel backgrounds, icons, and labels can fit in one draw if the icons
share an atlas and the row shares a clip. Giving each button its own clip can split that batch.
`Group::ordered` sorts groups before batching. Sorting has a CPU cost even when all the resulting
items share a draw call.

## Budget memory and offscreen work

`Scene::clear` retains capacity. The [allocation test](../../tests/allocation.rs) checks a warmed
workload with reusable buffers. Larger scenes, new glyphs, and new resources can still allocate.

When the camera moves over a retained scene, Oxirea can skip blocks of 64 consecutive sprites
or shapes outside the clip rectangle. This applies to runs of at least 128 instances. Record
nearby tiles together so more blocks fit entirely outside the view. Text, strokes, and effects
do not use this optimization. The `wide_level` benchmark pans over ten screens of tiles.

Atlas pages and render targets use four bytes per pixel for color data. A 2048 × 2048 page
uses 16 MiB. Release unused resources with `Graphics::unload` or `Graphics::destroy_target`.
The [glyph cache](../../src/font.rs) uses one byte per pixel and grows from 512 × 512 to
4096 × 4096 before resetting. Animating font size creates entries at multiple raster sizes.

Oxirea combines edits to a sprite [palette](../../src/graphics/palette.rs) into one table
upload when a draw or capture next uses it. The atlas stays unchanged.

A plain camera draws directly. A camera shader or palette adds one RGBA8 target the size
of the visible viewport in physical pixels. Using both adds a second one for the shader
output. Consecutive identical cameras share that work. Oxirea reuses the scene when only
shader parameters change, and reuses both inputs when only the camera palette changes.
It releases unused targets when the canvas is redrawn with fewer effects or destroyed.

A screen palette adds one window-sized target and a final draw.
If only the screen palette changes, Oxirea reuses the composited scene. `Replace` searches
sorted RGB keys. Prefer a sprite palette for a local color change.

`Nearest` scans up to 15 colors directly. For larger palettes it divides RGB space into
8 × 8 × 8 cells and keeps the colors that could win in each. `NearestOklab` caches the
palette's OKLab coordinates and uses 16 × 16 × 16 cells. The shader converts each visible
pixel once. Both modes score the pixel itself, searching the full palette if a cell has
more than 64 sRGB or 31 OKLab candidates. Floating-point rounding can change the winner
of a very close OKLab match across GPUs.

Each active palette and distance metric shares one grid across cameras and the window.
It uses a 132 KiB texture and a matching CPU buffer. Moving the camera or changing sprites
reuses the grid. Edits rebuild it on the next draw without a separate table upload.
`set_screen_palette(None)` removes the window pass. Oxirea frees grids at the end of
the first frame in which no view uses them.

## Measure the work you changed

From the repository root, run the benchmark that isolates your change:

```bash
cargo bench --locked --all-features --bench scene    # Record drawing commands
cargo bench --locked --all-features --bench canvas   # Prepare draws without rendering pixels
cargo bench --locked --all-features --bench frame    # Render offscreen and wait for completion
cargo bench --locked --all-features --bench touch    # Match pointer events to zones
cargo bench --locked --all-features --bench image    # Generate images and pack atlases
```

[Canvas](../../benches/canvas.rs) uses `Stage::blind`. [Frame](../../benches/frame.rs) uses
`Stage::new` and calls `Stage::finish` to include backend completion. Compare runs on the same
machine and driver. A software renderer such as Mesa's llvmpipe shifts rendering work to the CPU.
`nearest_palette` and `nearest_oklab` move the same full-screen image under a fixed palette.

These historical medians come from an M4 MacBook Air with macOS 27.2 and Rust 1.99:

| Operation | Median |
| --- | ---: |
| Record 10,000 sprites | 27 µs |
| Record 10,000 circles | 59 µs |
| Prepare 10,000 recorded sprites on the CPU | 11 µs |
| Prepare the same sprites in ordered groups | 139 µs |
| Match a tap against 5,000 zones | 13 µs |
| Process an unchanged menu frame | 5 µs |

## Windowed measurements

These comparisons measure process CPU time, not GPU time or elapsed frame time. The repository
benchmarks above isolate individual operations and do not run Macroquad.

At 1280 × 720 and 60 Hz, moving sprites used the following CPU time per frame on the M4
MacBook Air. The comparison used Macroquad 0.4 with Miniquad 0.4.11.

| Moving sprites | Oxirea (Metal) | Macroquad (Metal) | Macroquad (OpenGL) |
| ---: | ---: | ---: | ---: |
| 1,000 | 1.11 ms | 1.55 ms | 2.08 ms |
| 10,000 | 1.37 ms | 4.08 ms | 4.17 ms |

In three Linux games using Mesa software rendering, median idle CPU use ranged from 468–985%
with continuous rendering in Macroquad and 0.0–1.5% with event-driven updates in Oxirea 0.1.1.
Each median covers three alternating release runs. One logical core is 100%; 0.0% means no CPU
use registered during the sample. This comparison measures the cost of drawing idle frames,
not renderer throughput at matched frame rates.

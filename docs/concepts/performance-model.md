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

For a static, opaque camera effect without a palette, `Canvas::draw_cached_effect` keeps
the finished pixels in that same target. Redrawing a moving overlay then costs a texture
sample instead of another shader run. Changing the scene or shader parameters requires
an extra pass and one temporary input per distinct viewport size for that frame. Equal
sizes share the input. Use ordinary draws for animated effects and translucent layers.

On Metal, `FramePresenter` can upload one-bit rows directly for `Native` and `Integer`
fits. A 400 × 240 frame uses 12,480 bytes including row padding instead of 384,000 RGBA
bytes. Shrinking an integer fit below 1× or transforming the source beyond inversion
allocates an expanded texture on demand. The presenter keeps it until `destroy`.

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
cargo bench --locked --bench monochrome              # Time polygon fills and count allocations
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

## Monotron frame costs

The [harbour](../../examples/displays/main.rs) uses a 192 × 112 game grid. A camera
effect still shades the **physical viewport**. At 1152 × 672 the extra RGBA8 layer
holds 2.95 MiB of pixels. At twice the width and height it holds 11.81 MiB. Lowering
the grid dimensions alone won't shrink that layer.

Load only the shaders you offer, once at startup. A plain camera needs no extra pass.
For a single picture, `Sprite::with_effect` avoids the camera layer. For a tile map,
keep the filtered draws together and draw the HUD last. None of the three shaders
needs a clock: a still scene can wait for input with `Flow::Wait`.

To compare redraws at 1×, 6× and 12×, run:

```bash
cargo bench --locked --all-features --bench frame -- monotron --sample-size 1 --sample-count 31
```

The [benchmark](../../benches/frame.rs) moves a boat over the harbour backdrop by one game
pixel per frame and checks that each frame repainted. `plain` draws directly. `copy` adds
a camera layer with a shader that returns `picture(uv)` unchanged. Compare an effect with
`copy` to isolate its shading cost, or with `plain` to budget the full change.

| Renderer | Physical pixels | Plain | Copy | LCD | CRT | Print |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Metal, virtual Mac | 1152 × 672 | 0.215 ms | 0.232 ms | 0.236 ms | 0.263 ms | 0.280 ms |
| Metal, virtual Mac | 2304 × 1344 | 0.261 ms | 0.325 ms | 0.379 ms | 0.458 ms | 0.523 ms |
| Mesa, software | 1152 × 672 | 5.9 ms | 11.4 ms | 14.5 ms | 19.1 ms | 25.5 ms |
| Mesa, software | 2304 × 1344 | 24.1 ms | 51.0 ms | 55.8 ms | 73.0 ms | 100.6 ms |

Each cell is the median of three run medians. These are **whole offscreen frames**,
including the wait for completion, after a warm-up frame. They exclude shader loading,
window presentation and pixel readback. Compare columns within a row: the Metal runs
predate the retained camera optimizations in 0.2, and the Mesa runs use Oxirea 0.3.0.

The Mac used Apple's paravirtual device on macOS 27.3.1 with Rust 1.100.1 and 301 samples
per run. Linux used one x86-64 vCPU, llvmpipe (Mesa 25.0.7), Rust 1.101 and 31 samples.
Measure on the target device before choosing a frame rate. Neither setup predicts iPhone performance.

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

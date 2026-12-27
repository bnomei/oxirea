# Performance model

An idle menu, a scrolling map, and an animated character each benefit from a different kind of
reuse. Choose what to keep based on the work you want to avoid.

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

A scene that nobody changed, drawn again with the same camera, is neither copied nor compared,
however large it is. That holds for the scenes at the start of a canvas: after the first one that
differs, the rest are copied again. So draw what rests before what moves, each in its own scene.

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
- Sprites using the same effect can batch together. Switching effects starts a new batch.

For example, a row of panel backgrounds, icons, and labels can fit in one draw if the icons
share an atlas and the row shares a clip. Giving each button its own clip can split that batch.
`Group::ordered` sorts groups before batching. Sorting has a CPU cost even when all the resulting
items share a draw call.

## Budget memory and offscreen work

`Scene::clear` retains capacity. The [allocation test](../../tests/allocation.rs) checks a warmed
workload with reusable buffers. Larger scenes, new glyphs, and new resources can still allocate.
A camera that moves over a large scene copies only what it may show. From the second frame on, a
scene that did not change knows what each block of 64 neighboring sprites and shapes covers, and
blocks out of view are left out. So record a map in chunks or columns rather than in random order.
Strokes, text, effects and scenes recorded anew are always copied whole. The `wide_level`
benchmark pans over ten screens of tiles.

Atlas pages and render targets use four bytes per pixel for color data. A 2048 × 2048 page
uses 16 MiB. Release unused resources with `Graphics::unload` or `Graphics::destroy_target`.
The [glyph cache](../../src/font.rs) uses one byte per pixel and grows from 512 × 512 to
4096 × 4096 before resetting. Animating font size creates entries at multiple raster sizes.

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

These historical medians come from an M4 MacBook Air with macOS 27.2 and Rust 1.99:

| Operation | Median |
| --- | ---: |
| Record 10,000 sprites | 27 µs |
| Record 10,000 circles | 59 µs |
| Prepare 10,000 recorded sprites on the CPU | 11 µs |
| Prepare the same sprites in ordered groups | 139 µs |
| Match a tap against 5,000 zones | 13 µs |
| Process an unchanged menu frame | 5 µs |

The [README comparison](../../README.md#performance) measures whole-process CPU time in a
windowed application. The repository benchmarks isolate individual operations and do not run
Macroquad. Adding their medians cannot reproduce the windowed measurement.

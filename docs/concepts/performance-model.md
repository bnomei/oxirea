# Performance model: record everything, paint what changed

Use this guide to predict what a frame costs and to measure the right part of it. The numbers in
the [README](../../README.md#performance) come from one machine; the rules below hold on all.

## What happens in a frame

```text
record        Scene::sprite, shape, text …   packs each item once, 36 bytes
draw          Canvas::draw                   copies the runs, sets type, sorts ordered groups
compare       end of the frame               equal to what is shown? then stop here
submit        only when something changed    one upload and one draw call per batch
```

Each step is linear in the number of items. Sorting concerns ordered groups, not the items inside
them. A warm frame allocates nothing: scenes, recordings and batches reuse their memory, which
`tests/allocation.rs` checks.

## What makes a draw call

Neighbors in drawing order join one draw call when they agree on all of this:

- the atlas or target they show; shapes and text show none and join any neighbor
- the camera and the clip rectangle
- the kind of item

There are three kinds. Sprites, shapes and text are one. Quads, triangles and strokes are another.
Every effect is a kind of its own.

A list of buttons with panels, icons and labels is therefore one draw call, as long as the icons
share an atlas. A stroke between two sprites makes three. Record strokes together, or in one
ordered group, when there are many of them.

## What resting saves

`Flow::Wait` asks for no more frames, so a menu nobody touches runs no code. `Touch::moving` tells
when a finger still needs frames.

A game that returns `Flow::Continue` still saves the GPU work of every frame that looks like the
last one. The comparison reads the recording once and stops at the first difference.

The same holds for targets. Draw a target in every frame that shows it; it is painted again only
when its recording, its clear color or a picture in it changed. That pays off when the backdrop
covers many pixels several times over, not for a handful of sprites.

## What hidden things cost

Items outside the camera are copied and compared like all others, about a nanosecond each, and the
GPU drops them before it paints a pixel. Recording an item costs two to four times as much as
copying it. So a level of up to three screens is best recorded once, with a camera that moves over
it. In a wider one, record what is in view anew every frame.

Mesa's software renderer is the exception. There 9,000 hidden tiles double the time of a frame.
`wide_level` in `benches/frame.rs` measures it.

## Memory

- An atlas page takes four bytes per pixel on the GPU, 16 MB for a full page of 2048 by 2048. The
  copy in main memory is dropped after loading.
- A target takes four bytes per pixel until it is destroyed.
- Glyphs share one page with a byte per pixel. It starts at 512 pixels, doubles up to 4096 and
  starts over when it is full. Animating the size of text fills it quickly, because each pixel
  size is rasterized for itself. Scale a target instead.
- The window's recording exists twice, once as shown and once as it is being recorded.
- Recording is compiled into the game for speed, so each place that records a sprite or a shape
  adds about half a kilobyte of code. A loop or a helper function adds it once.

## Measure the right thing

Check that nothing broke, then run the bench that matches the question:

```bash
cargo test --all-features --locked

cargo bench --all-features --bench scene    # recording
cargo bench --all-features --bench canvas   # drawing without a GPU
cargo bench --all-features --bench frame    # whole frames, waiting for the GPU
cargo bench --all-features --bench touch    # matching fingers to zones
cargo bench --all-features --bench image    # painting and packing art
```

`canvas` uses a stage that paints nothing, so it isolates Oxirea's own work. `frame` includes the
driver. On a Linux machine without a GPU that driver is Mesa's software renderer, so compare its
results only with others from the same machine.

When a game is slow, time its own rules beside `Touch::draw` and `Canvas::draw` first. Then look at
how many pixels are painted: large transparent sprites on top of each other cost the GPU far more
than their number suggests.

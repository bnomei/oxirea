# Vision and scope

Oxirea connects a game's simulation to a native window or browser canvas. Its two main boundaries are `Frame`,
which gives the game access to the host for one callback, and `Scene`, which the game can
build, keep, and test independently of that callback.

## The game owns state across frames

Consider the [Rain lesson](../../src/examples/tier_d/d01_whole_game.rs). The game tracks the
bucket position, falling drop, score, and loss condition. Oxirea reports a drag in window points.
The game converts that position to world coordinates, moves the bucket, and records the result.
The same rules work with a native window or a [scripted test](../guides/test-a-frame.md).

| Responsibility | Oxirea | Your game |
| --- | --- | --- |
| Timing | Deliver input and frame times, schedule the next callback | Choose a simulation step and decide when to wait |
| Drawing | Map coordinates, batch draws, and render scenes | Select visible objects, layout, camera, and draw order |
| Resources | Pack images, upload atlases, and allocate render targets | Decide when to load, resize, unload, or destroy resources |
| Interaction | Match pointers to zones and report gestures | Define controls and interpret gestures as actions |
| Platform | Report lifecycle events and handle clipboard requests | Save state, play audio, connect services, and present native UI |

## A scene records drawing commands

A [Scene](../../src/scene.rs) stores drawing commands and named hit areas. It has no event loop
or entity lifecycle. Record an unchanging map once and draw it with a moving camera. Clear and
rebuild a separate scene for the actors. You can modify a scene as soon as `Canvas::draw`
returns. Draw both scenes on the same canvas: calling `Graphics::window` again
starts a new window recording.

A scene can outlive the resources it references. For example, a sprite keeps a `Region` after
`Graphics::unload`, but that region no longer draws. A successful change to a target's size also
invalidates earlier regions. Obtain a new `Target::region` and update any scenes that used the
old one. See [Graphics](../../src/graphics.rs) for resource lifetimes and the
[performance model](performance-model.md) for the cost of reusing a scene versus a target.

## A press belongs to the zone where it began

`Scene::zone` defines a rectangular hit area. `Touch::draw` maps zones through the camera and
clips them to the viewport. On the next `Touch::update`, a press selects the topmost matching
zone. This order matters: a dialog that opens in response to a click cannot capture that same
press with its new controls.

For a [drag](../../src/examples/tier_b/b02_drags.rs), `Gesture::zone` identifies the source and
`Gesture::over` identifies the zone under the pointer now. A game can use the first to select
an inventory item and the second to choose its destination. Read [Input](../../src/input.rs)
directly for gestures that combine multiple pointers or require raw event order.

## Integrate a simulation or signal graph

Call `Touch::update` once per frame, even when the simulation runs at a lower rate. Let each
simulation step read pending input, then call `Touch::consume`. This preserves a tap between
steps and prevents the next step from applying it twice. The [fixed-step lesson](../../src/examples/tier_b/b04_fixed_step.rs)
shows both cases.

- With [Moirai](https://github.com/bnomei/moirai), keep positions and visual components in the
  ECS world. After the update systems run, query the visible entities and record a scene.
  Use `Group::ordered` when draw order differs from query order.
- With [Wyrd](https://github.com/bnomei/wyrd), sample a control such as `touch.touched(Zone::Pad)`
  into a graph input. Settle the graph, apply the output to the game state, then draw the gate
  in its new position. Oxirea needs neither graph handles nor entity IDs to draw it.

## Handle platform lifecycle events

Call [`run`](../../src/host.rs) on the main thread. On focus loss, Oxirea releases held keys
and cancels active pointers. Handle `Event::Suspended` and `Event::CloseRequested` in the
callback if you need to save progress. On iOS, `run` never returns and `Flow::Exit` behaves
like `Flow::Wait`. On macOS, quitting from the Dock can also terminate the process without
returning from `run`. In a [browser](../guides/build-for-web.md), `run` returns after startup
and the browser schedules frames.

`Host::native_view` exposes the platform's `UIView`, `NSView`, or X11 window ID for integrations
such as a native settings sheet. It returns null in a browser or test stage. Keep platform-specific code
outside the simulation so the same rules run in tests.

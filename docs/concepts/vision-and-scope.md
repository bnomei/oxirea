# Vision and scope: a window, a scene and a finger

Oxirea is the thin layer between a game's rules and the systems it runs on. It exists because
several small games needed the same few things on iOS, macOS and Linux: a window that behaves,
sharp 2D drawing, reliable touch, and no battery use while nothing happens.

It is a library, not an engine. There is no scene tree, entity, asset pipeline or editor.

## What Oxirea owns and what the game owns

| Oxirea owns | The game owns |
| --- | --- |
| The window, the display link and the clock of a frame | Rules, fixed steps, saved games and networking |
| Packing art into atlases and handing it to the GPU | Which art exists, when it loads and when it goes |
| Drawing scenes, targets and effects | Entities, animation, layout and camera movement |
| Turning fingers and the mouse into taps, holds and drags | What a tap means |
| Text events, the clipboard and the close button | Sound, gamepads and services such as StoreKit |

`Host::native_view` returns the `NSView`, `UIView` or X11 window, so a game can put a system sheet
or form above its picture without help from Oxirea.

## A scene is a value

`Scene` is the boundary between a game and its picture. It holds no GPU handle and borrows
nothing, which has three consequences:

1. Any part of a game can record into one, on any thread, in any order. `Group::ordered` restores
   the order that matters.
2. A test can look at a scene or play a whole game on `testkit::Stage`, without a window.
3. Oxirea can compare two recordings and leave the GPU alone when they are equal. A game never
   has to say what changed.

The price is recording everything that is visible in every frame. The
[performance model](performance-model.md) shows what that costs.

## Zones instead of widgets

There is no button type. A game draws whatever it likes and names a rectangle: `scene.zone(name,
rect)`. `Touch` matches fingers to the zones of the last picture and reports gestures by name.

`Touch::feel` answers how a zone should look right now, so press, hover and hold effects need no
state in the game. Zones move, scale and clip with the group they are recorded in.

Two-finger gestures and flicks are left out on purpose. `Input::pointers` has every finger for a
game that needs them.

## Next to an ECS or a signal graph

Oxirea depends on neither, and connects to both through plain data.

- With an ECS such as [Moirai](https://github.com/bnomei/moirai), keep `Sprite`, `Shape` and
  positions as components. One system walks them and records a `Scene`, which is a resource.
- With a signal graph such as [Wyrd](https://github.com/bnomei/wyrd), sample `Touch` into senses
  before the graph settles, and read its outputs while recording. `Touch::touched` and
  `Touch::pressed` keep a tap that came and went between two steps.

In both cases call `Touch::consume` where the step has read them, not once per frame.

## What stays the same on every system

The same source draws the same shapes, because Metal and OpenGL ES compile one shared shader. The
pixel tests run on both. Events have one vocabulary and one order: losing the window's focus
releases every key and cancels every finger, and a suspended game sees `Event::Suspended` before
its frames stop.

Some things differ because the systems do. iOS apps fill the screen and never end themselves.
Linux means X11, also through XWayland. Windows, Android and the web are not supported.

# Test a frame without a window

Use `testkit::Stage` to call your game's frame callback with a screen size, a clock, and input
you control. Enable [the `testkit` feature](../../README.md#features) on your dev-dependency.

## Check a tap and a miss

Save this as `tests/switch.rs` in your game project. The test uses `Stage::blind` because the
contract it checks is whether a tap changes state. It needs no display or graphics driver.

```rust,test_harness
use oxirea::{prelude::*, testkit::Stage};

#[test]
fn only_a_tap_inside_the_panel_toggles_the_switch() {
    let mut stage = Stage::blind(400.0, 300.0);
    let mut touch = Touch::default();
    let mut scene = Scene::default();
    let mut on = false;
    let mut states = Vec::new();
    let mut game = |frame: &mut Frame<'_>| {
        touch.update(frame.input, frame.time);
        if touch.tapped("switch") {
            on = !on;
        }
        states.push(on);
        touch.consume();

        scene.clear();
        scene.zone("switch", Rect::new(120.0, 110.0, 160.0, 80.0));
        touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, frame.screen.camera());
        Flow::Wait
    };

    stage.frame(0.0, &mut game);
    stage.tap((200.0, 150.0));
    assert_eq!(stage.frame(0.02, &mut game), Flow::Wait);
    stage.tap((20.0, 20.0));
    stage.frame(0.02, &mut game);
    assert_eq!(states, [false, true, true]);
}
```

Run `cargo test --test switch`. Expect one passing test. Move the first tap to `(20.0, 20.0)`
and the assertion should fail because both taps now miss.

The first frame registers the zone. `Stage::tap` queues a press and release in window points;
the next `Stage::frame` delivers both. `Flow::Wait` reports the game's scheduling request.
The stage never sleeps or advances on its own, so the test must drive each frame explicitly.

For a real game, pass the same callback you use with `run`. The [Rain lesson](../../src/examples/tier_d/d01_whole_game.rs)
shows how to inspect game state between frames without duplicating the rules in a test.

## Check rendered pixels

Use `Stage::new` when you need to verify the drawing itself. It creates an offscreen surface
on the platform graphics backend. On Linux, Mesa can provide software rendering.

1. Create the stage and load assets through `stage.graphics()`.
2. Draw a visible shape or sprite in the callback. A zone alone has no pixels.
3. After `stage.frame`, call `stage.picture()` and sample a pixel inside the shape, away from
   antialiased edges. `picture()` returns an error on a blind stage.

Run the [first-frame lesson](../../src/examples/tier_a/a01_first_frame.rs) from the Oxirea checkout
to check your offscreen setup:

```bash
cargo test --locked --all-features --doc -- a01_first_frame
```

See [Stage](../../src/testkit.rs) for scripted pointer events and
[the pixel tests](../../tests/pixels.rs) for rendering assertions.

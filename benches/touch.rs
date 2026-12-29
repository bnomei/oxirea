//! Per-frame cost of hit testing and registering touch zones on a blind stage.

#[path = "common.rs"]
mod common;

use common::bodies;
use divan::{black_box, Bencher};
use oxirea::prelude::*;
use oxirea::testkit::Stage;

fn main() {
    divan::main();
}

/// After the first frame registers the zones, each miss scans the entire list.
#[divan::bench(args = [50, 500, 5_000])]
fn a_tap_beside_every_zone(bencher: Bencher, count: usize) {
    let mut stage = Stage::blind(1280.0, 720.0);
    let (mut scene, mut touch) = (Scene::default(), Touch::default());
    for (i, body) in bodies(count).iter().enumerate() {
        scene.zone(
            i,
            Rect::centered(body.at.max(vec2(60.0, 60.0)), (44.0, 44.0)),
        );
    }
    bencher.bench_local(|| {
        stage.tap((5.0, 5.0));
        stage.frame(1.0 / 60.0, &mut |frame| {
            touch.update(black_box(frame.input), frame.time);
            touch.consume();
            let camera = frame.screen.camera();
            touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
            Flow::Continue
        });
    });
}

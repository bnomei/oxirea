//! Drawing a recorded scene without a GPU: copying, setting type, sorting, and noticing that
//! nothing changed.

#[path = "common.rs"]
mod common;

use common::{blind, bodies, font, record_bodies, show, SCREEN};
use divan::counter::ItemsCount;
use divan::{black_box, Bencher};
use oxirea::prelude::*;

fn main() {
    divan::main();
}

const COUNTS: [usize; 2] = [1_000, 10_000];

/// Two scenes that differ in one item, so no frame equals the one before.
fn alternate(bencher: Bencher, items: usize, mut record: impl FnMut(&mut Scene, Region)) {
    let (mut stage, sheet) = blind();
    let mut scenes = [Scene::new(), Scene::new()];
    for (turn, scene) in scenes.iter_mut().enumerate() {
        record(scene, sheet);
        scene.panel(Rect::new(0.0, 0.0, turn as f32, 1.0), 0.0, Color::WHITE);
    }
    let mut turn = 0;
    bencher.counter(ItemsCount::new(items)).bench_local(|| {
        turn ^= 1;
        show(&mut stage, black_box(&scenes[turn]));
        assert!(stage.painted());
    });
}

#[divan::bench(args = COUNTS)]
fn sprites(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    alternate(bencher, count, |scene, sheet| {
        record_bodies(scene, sheet, &bodies)
    });
}

#[divan::bench(args = COUNTS)]
fn sprites_in_ordered_groups(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    alternate(bencher, count, |scene, sheet| {
        for body in &bodies {
            let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
            let order = Group::ordered(body.at.y as i32);
            scene.group(order, |scene| scene.sprite(body.at, sprite));
        }
    });
}

#[divan::bench(args = [2_000])]
fn letters(bencher: Bencher, count: usize) {
    let font = font();
    let line = "The quick brown fox jumps over the lazy dog, twice.";
    let lines = count / line.len();
    alternate(bencher, lines * line.len(), |scene, _| {
        for i in 0..lines {
            scene.text(&font, line, (20.0, i as f32 * 20.0), 16.0, Color::WHITE);
        }
    });
}

/// The whole price of a frame that shows what the last one did.
#[divan::bench(args = COUNTS)]
fn unchanged_sprites(bencher: Bencher, count: usize) {
    let (mut stage, sheet) = blind();
    let mut scene = Scene::new();
    record_bodies(&mut scene, sheet, &bodies(count));
    show(&mut stage, &scene);
    bencher.counter(ItemsCount::new(count)).bench_local(|| {
        show(&mut stage, black_box(&scene));
        assert!(!stage.painted());
    });
}

/// One track in four panes, each with its own camera.
#[divan::bench]
fn four_cameras(bencher: Bencher) {
    let (mut stage, sheet) = blind();
    let mut scene = Scene::new();
    record_bodies(&mut scene, sheet, &bodies(2_000));
    let pane = SCREEN * 0.5;
    let mut turn = 0.0;
    bencher
        .counter(ItemsCount::new(8_000usize))
        .bench_local(|| {
            turn = 1.0 - turn;
            stage.frame(1.0 / 60.0, &mut |frame| {
                let mut window = frame.graphics.window(Color::BLACK);
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let view = Rect::from_origin_size(vec2(x, y) * pane, pane);
                    window.draw(
                        &scene,
                        Camera::new(Rect::new(turn, 0.0, 640.0, 360.0), view),
                    );
                }
                Flow::Continue
            });
        });
}

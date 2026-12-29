//! Scene recording costs per sprite, shape, text character and stroke segment.

#[path = "common.rs"]
mod common;

use common::{blind, bodies, font, record_bodies};
use divan::counter::ItemsCount;
use divan::{black_box, Bencher};
use oxirea::prelude::*;

fn main() {
    divan::main();
}

const COUNTS: [usize; 2] = [1_000, 10_000];

fn record(bencher: Bencher, items: usize, mut each: impl FnMut(&mut Scene)) {
    let mut scene = Scene::new();
    bencher.counter(ItemsCount::new(items)).bench_local(|| {
        scene.clear();
        each(black_box(&mut scene));
        scene.len()
    });
}

#[divan::bench(args = COUNTS)]
fn sprites(bencher: Bencher, count: usize) {
    let (sheet, bodies) = (blind().1, bodies(count));
    record(bencher, count, |scene| {
        record_bodies(scene, sheet, black_box(&bodies))
    });
}

/// Each body in a group of its own, as when sorting by depth.
#[divan::bench(args = COUNTS)]
fn sprites_in_ordered_groups(bencher: Bencher, count: usize) {
    let (sheet, bodies) = (blind().1, bodies(count));
    record(bencher, count, |scene| {
        for body in black_box(&bodies) {
            let order = Group::ordered(body.at.y as i32);
            let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
            scene.group(order, |scene| scene.sprite(body.at, sprite));
        }
    });
}

/// Measures recording per-sprite parameters. The blind stage accepts empty shader
/// source because it never compiles or runs the effect.
#[divan::bench(args = COUNTS)]
fn sprites_with_an_effect(bencher: Bencher, count: usize) {
    let (mut stage, sheet) = blind();
    let effect = stage.graphics().load_effect("wind", "").unwrap();
    let bodies = bodies(count);
    record(bencher, count, |scene| {
        for body in black_box(&bodies) {
            let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
            scene.sprite(body.at, sprite.with_effect(effect, [body.angle; 4]));
        }
    });
}

#[divan::bench(args = COUNTS)]
fn panels(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    record(bencher, count, |scene| {
        for body in black_box(&bodies) {
            scene.panel(Rect::centered(body.at, (40.0, 20.0)), 6.0, Color::WHITE);
        }
    });
}

#[divan::bench(args = COUNTS)]
fn circles(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    record(bencher, count, |scene| {
        for body in black_box(&bodies) {
            scene.shape(body.at, Shape::circle(5.0, Color::WHITE));
        }
    });
}

/// Counts ASCII characters in complete lines, including spaces that produce no ink.
#[divan::bench(args = [2_000])]
fn letters(bencher: Bencher, count: usize) {
    let font = font();
    let line = "The quick brown fox jumps over the lazy dog, twice.";
    let lines = count / line.len();
    record(bencher, lines * line.len(), |scene| {
        for i in 0..lines {
            scene.text(
                &font,
                black_box(line),
                (20.0, i as f32 * 20.0),
                16.0,
                Color::WHITE,
            );
        }
    });
}

/// Segments of one long joined stroke.
#[divan::bench(args = COUNTS)]
fn stroke_segments(bencher: Bencher, count: usize) {
    let points: Vec<_> = bodies(count + 1).iter().map(|body| body.at).collect();
    record(bencher, count, |scene| {
        scene.stroke(black_box(&points), 4.0, Color::WHITE)
    });
}

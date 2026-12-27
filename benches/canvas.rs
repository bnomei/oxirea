//! Drawing a recorded scene without a GPU: copying, setting type, sorting, and noticing that
//! nothing changed.

#[path = "common.rs"]
mod common;

use common::{blind, bodies, font, record_bodies, record_world, show, SCREEN};
use divan::counter::ItemsCount;
use divan::{black_box, Bencher};
use oxirea::prelude::*;
use oxirea::testkit::Stage;

fn main() {
    divan::main();
}

const COUNTS: [usize; 2] = [1_000, 10_000];

/// One scene below a camera that never rests, so every frame copies all of it.
fn pan(bencher: Bencher, items: usize, mut record: impl FnMut(&mut Scene, Region)) {
    let (mut stage, sheet) = blind();
    let (mut scene, mut left) = (Scene::new(), 0.0);
    record(&mut scene, sheet);
    bencher.counter(ItemsCount::new(items)).bench_local(|| {
        left = (left + 1.0) % 1024.0;
        stage.frame(1.0 / 60.0, &mut |frame| {
            let world = Rect::from_origin_size(vec2(left, 0.0), SCREEN);
            let camera = Camera::new(world, frame.screen.bounds());
            let mut window = frame.graphics.window(Color::BLACK);
            window.draw(black_box(&scene), camera);
            Flow::Continue
        });
        assert!(stage.painted());
    });
}

#[divan::bench(args = COUNTS)]
fn sprites(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    pan(bencher, count, |scene, sheet| {
        record_bodies(scene, sheet, &bodies)
    });
}

#[divan::bench(args = COUNTS)]
fn sprites_in_ordered_groups(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    pan(bencher, count, |scene, sheet| {
        for body in &bodies {
            let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
            let order = Group::ordered(body.at.y as i32);
            scene.group(order, |scene| scene.sprite(body.at, sprite));
        }
    });
}

/// Orders so fine that hardly two are equal.
#[divan::bench(args = COUNTS)]
fn sprites_in_finely_ordered_groups(bencher: Bencher, count: usize) {
    let bodies = bodies(count);
    pan(bencher, count, |scene, sheet| {
        for body in &bodies {
            let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
            let order = Group::ordered((body.at.y * 1000.0) as i32);
            scene.group(order, |scene| scene.sprite(body.at, sprite));
        }
    });
}

#[divan::bench(args = [2_000])]
fn letters(bencher: Bencher, count: usize) {
    let font = font();
    let line = "The quick brown fox jumps over the lazy dog, twice.";
    let lines = count / line.len();
    pan(bencher, lines * line.len(), |scene, _| {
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

/// A level recorded once, below a score that changes in every frame.
#[divan::bench(args = [1_000, 10_000, 30_000])]
fn unchanged_sprites_below_a_score(bencher: Bencher, count: usize) {
    let (mut stage, sheet) = blind();
    let (mut level, mut score, mut points) = (Scene::new(), Scene::new(), 0.0);
    record_bodies(&mut level, sheet, &bodies(count));
    bencher.counter(ItemsCount::new(count)).bench_local(|| {
        points += 1.0;
        score.clear();
        score.panel(Rect::new(0.0, 0.0, points, 8.0), 0.0, Color::WHITE);
        stage.frame(1.0 / 60.0, &mut |frame| {
            let camera = frame.screen.camera();
            let mut window = frame.graphics.window(Color::BLACK);
            window.draw(black_box(&level), camera);
            window.draw(&score, camera);
            Flow::Continue
        });
        assert!(stage.painted());
    });
}

/// All the CPU does for a whole frame of a game: recording, sorting, setting type and drawing.
#[divan::bench]
fn world(bencher: Bencher) {
    let (mut stage, sheet) = blind();
    let (font, mut bodies, mut scene) = (font(), bodies(300), Scene::default());
    bencher.bench_local(|| {
        for body in &mut bodies {
            body.at.x += 0.5;
        }
        scene.clear();
        record_world(&mut scene, &font, sheet, black_box(&bodies));
        show(&mut stage, &scene);
        assert!(stage.painted());
    });
}

/// The first frame of a page of text: every glyph is new.
#[divan::bench]
fn new_letters(bencher: Bencher) {
    let font = font();
    let mut scene = Scene::new();
    for (row, size) in [16.0, 18.0, 32.0].into_iter().enumerate() {
        let text = "Changes are saved: PLAY 0123456789, jumps over the lazy dog";
        let at = (20.0, 50.0 + 50.0 * row as f32);
        scene.text(&font, text, at, size, Color::WHITE);
    }
    bencher
        .with_inputs(|| Stage::blind(SCREEN.x, SCREEN.y))
        .bench_local_values(|mut stage| {
            show(&mut stage, black_box(&scene));
            stage
        });
}

/// One track in four panes, each with a camera of its own that moves.
#[divan::bench]
fn four_cameras(bencher: Bencher) {
    let (mut stage, sheet) = blind();
    let mut scene = Scene::new();
    record_bodies(&mut scene, sheet, &bodies(2_000));
    let pane = SCREEN * 0.5;
    let mut left = 0.0;
    bencher
        .counter(ItemsCount::new(8_000usize))
        .bench_local(|| {
            left = (left + 1.0) % 1024.0;
            stage.frame(1.0 / 60.0, &mut |frame| {
                let mut window = frame.graphics.window(Color::BLACK);
                for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let view = Rect::from_origin_size(vec2(x, y) * pane, pane);
                    window.draw(
                        &scene,
                        Camera::new(Rect::new(left, 0.0, 640.0, 360.0), view),
                    );
                }
                Flow::Continue
            });
        });
}

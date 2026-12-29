//! Offscreen frame timings include GPU completion. Compare runs on the same renderer:
//! Linux may use Mesa software rendering.

#[path = "common.rs"]
mod common;

use common::{bodies, font, record_bodies, record_menu, record_world, sheet, show, SCREEN};
use divan::Bencher;
use oxirea::prelude::*;
use oxirea::testkit::Stage;

fn main() {
    divan::main();
}

fn stage() -> (Stage, Region) {
    let mut stage = Stage::new(SCREEN.x, SCREEN.y).unwrap();
    let sheet = sheet(&mut stage);
    (stage, sheet)
}

#[divan::bench(args = [1_000, 10_000])]
fn swarm(bencher: Bencher, count: usize) {
    let (mut stage, sheet) = stage();
    let mut bodies = bodies(count);
    let mut scene = Scene::new();
    bencher.bench_local(|| {
        for body in &mut bodies {
            body.angle += 0.01;
        }
        scene.clear();
        record_bodies(&mut scene, sheet, &bodies);
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// Move one square to force a repaint with minimal geometry.
#[divan::bench]
fn one_square(bencher: Bencher) {
    let (mut stage, mut scene, mut turn) = (stage().0, Scene::new(), 0.0);
    bencher.bench_local(|| {
        turn = 1.0 - turn;
        scene.clear();
        scene.panel(Rect::new(turn, 0.0, 8.0, 8.0), 0.0, Color::WHITE);
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// Move the boat every frame. `copy` isolates the cost of a camera pass without shading.
#[divan::bench(consts = [1, 6, 12], args = ["plain", "copy", "crt", "lcd", "print"])]
fn monotron<const SCALE: u32>(bencher: Bencher, mode: &str) {
    use oxirea::monotron::{CRT, LCD, PRINT};

    let world = Rect::new(0., 0., 192., 112.);
    let size = world.size() * SCALE as f32;
    let mut stage = Stage::new(size.x, size.y).unwrap();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let image = Image::from_png(include_bytes!("../examples/displays/harbour.png")).unwrap();
    let sheet = atlas.add(&image).unwrap();
    stage.graphics().load(atlas).unwrap();
    let mut camera = Camera::new(world, stage.screen().bounds());
    let shader = match mode {
        "plain" => None,
        "copy" => Some("vec4 effect(vec2 uv) { return picture(uv); }"),
        "crt" => Some(CRT),
        "lcd" => Some(LCD),
        "print" => Some(PRINT),
        _ => unreachable!(),
    };
    if let Some(shader) = shader {
        let effect = stage.graphics().load_effect(mode, shader).unwrap();
        camera = camera.with_effect(effect, [world.w, world.h, 0., 0.]);
    }
    let coast = Sprite::new(sheet.part(0, 0, 192, 112));
    let boat = Sprite::new(sheet.part(80, 112, 24, 16));
    let (mut scene, mut turn) = (Scene::new(), 0.0);
    let mut draw = |frame: &mut Frame<'_>| {
        turn = 1.0 - turn;
        scene.clear();
        scene.sprite(world.center(), coast);
        scene.sprite((80. + turn, 64.), boat);
        frame.graphics.window(Color::BLACK).draw(&scene, camera);
        Flow::Continue
    };
    // Keep first use (pipeline creation and target allocation) outside the samples.
    stage.frame(0., &mut draw);
    stage.finish();
    bencher.bench_local(|| {
        stage.frame(1. / 60., &mut draw);
        stage.finish();
        assert!(stage.painted());
    });
}

/// Move a full-screen gradient under a fixed palette so only the search cache is reusable.
#[divan::bench(args = [8, 16, 64, 256])]
fn nearest_palette(bencher: Bencher, count: u32) {
    match_palette(bencher, count, ScreenPalette::Nearest);
}

#[divan::bench(args = [8, 16, 64, 256])]
fn nearest_oklab(bencher: Bencher, count: u32) {
    match_palette(bencher, count, ScreenPalette::NearestOklab);
}

fn match_palette(bencher: Bencher, count: u32, mode: fn(Palette) -> ScreenPalette) {
    let (mut stage, sheet) = stage();
    let colors: Vec<_> = (0..count).map(|i| Color::hex(i * 0x9e3779)).collect();
    let palette = stage.graphics().create_palette(&colors).unwrap();
    stage
        .graphics()
        .set_screen_palette(Some(mode(palette)))
        .unwrap();
    let sprite = Sprite::new(sheet).with_size(SCREEN);
    let (mut scene, mut turn) = (Scene::new(), 0.0);
    bencher.bench_local(|| {
        turn = 1.0 - turn;
        scene.clear();
        scene.sprite(SCREEN * 0.5 + vec2(turn, 0.0), sprite);
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// Render the same mixed scene as `canvas::world`.
#[divan::bench]
fn world(bencher: Bencher) {
    let (mut stage, sheet) = stage();
    let (font, mut bodies, mut scene) = (font(), bodies(300), Scene::default());
    bencher.bench_local(|| {
        for body in &mut bodies {
            body.at.x += 0.5;
        }
        scene.clear();
        record_world(&mut scene, &font, sheet, &bodies);
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// A level ten screens wide, recorded once, with a camera that pans over it.
#[divan::bench]
fn wide_level(bencher: Bencher) {
    let (mut stage, sheet) = stage();
    let (mut scene, mut left) = (Scene::<()>::new(), 0.0);
    for i in 0..10_000u16 {
        let at = vec2(f32::from(i / 25), f32::from(i % 25)) * 32.0 + 16.0;
        let tile = Sprite::new(sheet.cell(16, 16, i % 64));
        scene.sprite(at, tile.with_size((32.0, 32.0)));
    }
    bencher.bench_local(|| {
        left = (left + 5.0) % (9.0 * SCREEN.x);
        stage.frame(1.0 / 60.0, &mut |frame| {
            let camera = Camera::new(
                Rect::new(left, 0.0, SCREEN.x, SCREEN.y),
                frame.screen.bounds(),
            );
            frame.graphics.window(Color::BLACK).draw(&scene, camera);
            Flow::Continue
        });
        stage.finish();
    });
}

/// Alternate sprites and strokes to force a batch boundary after each item.
#[divan::bench(args = [100, 1_000])]
fn draw_calls(bencher: Bencher, count: usize) {
    let (mut stage, sheet) = stage();
    let (bodies, mut scene) = (bodies(count / 2), Scene::new());
    let mut turn = 0.0;
    bencher.bench_local(|| {
        turn = 1.0 - turn;
        scene.clear();
        for body in &bodies {
            let at = body.at + turn;
            scene.sprite(at, Sprite::new(sheet.cell(16, 16, body.cell)));
            scene.stroke(&[at, at + vec2(4.0, 2.0)], 2.0, Color::WHITE);
        }
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// Measure glyph cache growth and uploads over 60 consecutive font sizes.
#[divan::bench]
fn zooming_title(bencher: Bencher) {
    let (font, mut scene) = (font(), Scene::new());
    bencher
        .with_inputs(|| stage().0)
        .bench_local_values(|mut stage| {
            for step in 0..60 {
                let size = 20.0 + step as f32;
                scene.clear();
                scene.text(&font, "Level complete!", (100.0, 300.0), size, Color::WHITE);
                show(&mut stage, &scene);
                stage.finish();
            }
            stage
        });
}

/// Rebuild identical commands each frame to isolate repaint detection.
#[divan::bench]
fn resting_menu(bencher: Bencher) {
    let (mut stage, sheet) = stage();
    let (font, touch, mut scene) = (font(), Touch::default(), Scene::default());
    bencher.bench_local(|| {
        scene.clear();
        record_menu(&mut scene, &touch, &font, sheet);
        show(&mut stage, &scene);
        stage.finish();
    });
}

/// Move hover and touch input to a different button each frame.
#[divan::bench]
fn touched_menu(bencher: Bencher) {
    let (mut stage, sheet) = stage();
    let (font, mut touch, mut scene) = (font(), Touch::default(), Scene::default());
    let mut step = 0;
    bencher.bench_local(|| {
        step = (step + 1) % 40;
        let at = vec2(
            100.0 + 300.0 * (step % 4) as f32,
            100.0 + 48.0 * (step / 4) as f32,
        );
        stage
            .finger(PointerPhase::Down, at)
            .finger(PointerPhase::Cancel, at);
        stage.mouse(PointerPhase::Hover, at);
        stage.frame(1.0 / 60.0, &mut |frame| {
            touch.update(frame.input, frame.time);
            touch.consume();
            scene.clear();
            record_menu(&mut scene, &touch, &font, sheet);
            let camera = frame.screen.camera();
            touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
            Flow::Continue
        });
        stage.finish();
    });
}

//! Counts Rust allocations on the test thread, excluding graphics drivers.

use oxirea::monochrome::{Bitmap, LcdColor, PolygonFillRule};
use oxirea::prelude::*;
use oxirea::testkit::Stage;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: Every call is passed on unchanged; only a counter is added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn small_polygon_fills_allocate_nothing() {
    let mut bitmap = Bitmap::new(32, 8, LcdColor::Black);
    // All eight edges cross each row.
    let points = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| (4 * i, 8 * (i % 2)));
    let before = ALLOCATIONS.with(Cell::get);
    bitmap.fill_polygon(&points, LcdColor::White);
    bitmap.fill_polygon_with_rule(&points, PolygonFillRule::NonZero, LcdColor::White);
    assert_eq!(ALLOCATIONS.with(Cell::get) - before, 0);
    assert!(bitmap.data().iter().any(|&byte| byte != 0));
}

#[test]
fn a_warm_frame_allocates_nothing() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let mut stage = Stage::blind(640.0, 360.0);
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let art = atlas
        .add(&Image::filled(16, 16, Color::WHITE).unwrap())
        .unwrap();
    stage.graphics().load(atlas).unwrap();
    let backdrop = stage
        .graphics()
        .create_target(64, 64, Filter::Linear)
        .unwrap();
    let glow = stage.graphics().load_effect("glow", "").unwrap();
    let palette = stage
        .graphics()
        .create_palette(&[Color::BLACK, Color::WHITE])
        .unwrap();
    let (mut scene, mut still, mut touch) = (Scene::default(), Scene::new(), Touch::default());
    still.sprite((32.0, 32.0), Sprite::new(art));
    let mut turn = 0;
    let mut game = |frame: &mut Frame<'_>| {
        turn += 1;
        touch.update(frame.input, frame.time);
        touch.consume();
        scene.clear();
        for x in 0..128 {
            scene.sprite((x as f32, 0.), Sprite::new(art));
        }
        for i in 0..200u16 {
            let at = vec2(f32::from(i * 3 + turn % 5), f32::from(i));
            scene.sprite(at, Sprite::new(art).with_angle(f32::from(turn)));
            scene.group(Group::ordered(i32::from(200 - i)), |scene| {
                scene.panel(Rect::centered(at, (20.0, 20.0)), 4.0, Color::BLACK);
                scene.text(&font, "Label", at, 12.0, Color::WHITE);
                scene.zone(i, Rect::centered(at, (20.0, 20.0)));
            });
            scene.stroke(
                &[at, at + vec2(9.0, 2.0), at + vec2(3.0, 9.0)],
                2.0,
                Color::WHITE,
            );
            scene.sprite(at, Sprite::new(art).with_effect(glow, [1.0; 4]));
        }
        let area = Rect::new(0.0, 0.0, 64.0, 64.0);
        let mut target = frame.graphics.target(backdrop, Color::BLACK);
        target.draw(&still, Camera::new(area, area));
        let camera = frame.screen.camera();
        let mut window = frame.graphics.window(Color::BLACK);
        touch.draw(&mut window, &scene, camera);
        let mapped = camera.with_palette(ScreenPalette::NearestOklab(palette));
        window.draw(&still, mapped.with_effect(glow, [f32::from(turn); 4]));
        window.draw(&scene, mapped);
        Flow::Continue
    };
    for _ in 0..4 {
        stage.tap((30.0, 10.0)).frame(1.0 / 60.0, &mut game);
    }
    let before = ALLOCATIONS.with(Cell::get);
    for _ in 0..10 {
        stage.tap((30.0, 10.0)).frame(1.0 / 60.0, &mut game);
    }
    assert_eq!(ALLOCATIONS.with(Cell::get) - before, 0);
    assert!(stage.painted());
}

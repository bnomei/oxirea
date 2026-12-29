#![allow(dead_code)]

//! Shared benchmark fixtures for recording and rendering the same seeded sprite workloads.

use oxirea::prelude::*;
use oxirea::testkit::Stage;

/// Logical extent used for sprite positions and the stage camera.
pub const SCREEN: Vec2 = Vec2::new(1280.0, 720.0);

/// Parses the bundled typeface so scene benchmarks can exclude font loading.
pub fn font() -> Font {
    Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap()
}

/// A stage that skips the GPU, with a sheet of 64 cells of 16 by 16 pixels.
pub fn blind() -> (Stage, Region) {
    let mut stage = Stage::blind(SCREEN.x, SCREEN.y);
    let sheet = sheet(&mut stage);
    (stage, sheet)
}

/// Loads an eight-by-eight grid of colored discs into this stage's atlas.
pub fn sheet(stage: &mut Stage) -> Region {
    let art = Image::painted(128, 128, |at| {
        let inside = (at % 16.0 - 8.0).length() < 7.5;
        let alpha = if inside { 1.0 } else { 0.0 };
        Color::from_unit(at.x / 128.0, at.y / 128.0, 0.5, alpha)
    });
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let sheet = atlas.add(&art.unwrap()).unwrap();
    stage.graphics().load(atlas).unwrap();
    sheet
}

/// Precomputed position, rotation in radians and sheet cell for one sprite.
#[derive(Copy, Clone)]
pub struct Body {
    pub at: Vec2,
    pub angle: f32,
    pub cell: u16,
}

/// Use a fixed seed so benchmark runs share the same sprite distribution.
pub fn bodies(count: usize) -> Vec<Body> {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut unit = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / 16_777_216.0
    };
    (0..count)
        .map(|i| Body {
            at: vec2(unit(), unit()) * SCREEN,
            angle: unit() * 6.0,
            cell: i as u16 % 64,
        })
        .collect()
}

/// Records the baseline sprite workload without depth groups or effects.
pub fn record_bodies(scene: &mut Scene, sheet: Region, bodies: &[Body]) {
    for body in bodies {
        let sprite = Sprite::new(sheet.cell(16, 16, body.cell));
        scene.sprite(body.at, sprite.with_angle(body.angle));
    }
}

/// A menu page: a header, 40 buttons with labels and icons, and a paragraph.
pub fn record_menu(scene: &mut Scene<u16>, touch: &Touch<u16>, font: &Font, icons: Region) {
    scene.text(font, "Settings", (40.0, 60.0), 32.0, Color::WHITE);
    for i in 0..40 {
        let corner = vec2(
            40.0 + 300.0 * f32::from(i % 4),
            90.0 + 48.0 * f32::from(i / 4),
        );
        let rect = Rect::from_origin_size(corner, (280.0, 40.0));
        let feel = touch.feel(i);
        let ground = Color::hex(0x33415C).mix(Color::WHITE, 0.1 * feel.hover + 0.2 * feel.press);
        scene.panel(rect, 8.0, ground);
        scene.sprite(corner + 20.0, Sprite::new(icons.cell(16, 16, i)));
        scene.text(
            font,
            "Sound effects",
            corner + vec2(44.0, 26.0),
            18.0,
            Color::WHITE,
        );
        scene.zone(i, rect);
    }
    for line in 0..4 {
        let y = 620.0 + 22.0 * line as f32;
        let text = "Changes are saved as soon as you leave this page, even offline.";
        scene.text(font, text, (40.0, y), 16.0, Color::hex(0xA0A8B8));
    }
}

/// Shared workload: 920 tiles, depth-sorted sprites with shadows, and a HUD.
pub fn record_world(scene: &mut Scene<u16>, font: &Font, sheet: Region, bodies: &[Body]) {
    for y in 0..23u16 {
        for x in 0..40u16 {
            let tile = Sprite::new(sheet.cell(16, 16, (x * 7 + y * 13) % 64));
            let at = vec2(f32::from(x), f32::from(y)) * 32.0 + 16.0;
            scene.sprite(at, tile.with_size((32.0, 32.0)));
        }
    }
    for body in bodies {
        scene.group(Group::ordered(body.at.y as i32), |scene| {
            let shade = Shape::ellipse((14.0, 6.0), Color::rgba(0, 0, 0, 90));
            scene.shape(body.at + vec2(0.0, 8.0), shade);
            scene.sprite(body.at, Sprite::new(sheet.cell(16, 16, body.cell)));
        });
    }
    scene.group(Group::ordered(10_000), |scene| {
        scene.shape((60.0, 60.0), Shape::ring(40.0, 8.0, Color::hex(0x33415C)));
        scene.shape(
            (60.0, 60.0),
            Shape::arc(40.0, 8.0, 0.0..0.7, Color::hex(0xF2A541)),
        );
        scene.text(font, "12 450", (1140.0, 40.0), 28.0, Color::WHITE);
        let button = Rect::new(1100.0, 640.0, 160.0, 56.0);
        scene.panel(button, 12.0, Color::hex(0x33415C));
        scene.text(font, "Build", (1150.0, 676.0), 22.0, Color::WHITE);
        scene.zone(1, button);
    });
}

/// Shows a scene on the whole window.
pub fn show<Z: 'static>(stage: &mut Stage, scene: &Scene<Z>) {
    stage.frame(1.0 / 60.0, &mut |frame| {
        let camera = frame.screen.camera();
        frame.graphics.window(Color::BLACK).draw(scene, camera);
        Flow::Continue
    });
}

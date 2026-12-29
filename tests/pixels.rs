//! What scenes look like on the platform's own graphics code: OpenGL ES on Linux, Metal on
//! Apple systems. Expected pixels are worked out by hand, not taken from a renderer.

use oxirea::prelude::*;
use oxirea::testkit::Stage;
use oxirea::GraphicsError;
use std::f32::consts::{FRAC_PI_2, PI};

const INK: Color = Color::BLACK;
const PAPER: Color = Color::WHITE;
const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 255, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn stage() -> Stage {
    Stage::new(64.0, 64.0).expect("a GPU or Mesa's software renderer")
}

/// Draws `scene` on white, one unit per pixel.
fn show(stage: &mut Stage, scene: &Scene) -> Image {
    stage.frame(0.0, &mut |frame| {
        let camera = frame.screen.camera();
        frame.graphics.window(PAPER).draw(scene, camera);
        Flow::Wait
    });
    stage.picture().unwrap()
}

fn drawn(record: impl FnOnce(&mut Scene)) -> Image {
    let mut scene = Scene::new();
    record(&mut scene);
    show(&mut stage(), &scene)
}

fn at(image: &Image, x: u32, y: u32) -> Color {
    image.pixel(x, y).unwrap()
}

/// Four colors: red and green above blue and black.
fn quarters(size: u32) -> Image {
    Image::painted(size, size, |at| {
        let half = size as f32 / 2.0;
        match (at.x < half, at.y < half) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => INK,
        }
    })
    .unwrap()
}

fn load(stage: &mut Stage, filter: Filter, images: &[&Image]) -> Vec<Region> {
    let mut atlas = AtlasBuilder::new(filter);
    let regions = images.iter().map(|image| atlas.add(image).unwrap());
    let regions = regions.collect();
    stage.graphics().load(atlas).unwrap();
    regions
}

#[test]
fn sprites_keep_every_pixel_and_know_up_from_down() {
    let mut stage = stage();
    let art = Image::painted(5, 3, |at| {
        Color::rgb((at.x * 40.0) as u8, (at.y * 60.0) as u8, 9)
    });
    let art = art.unwrap();
    let region = load(&mut stage, Filter::Nearest, &[&quarters(8), &art])[1];
    let mut scene = Scene::new();
    scene.sprite((10.0, 20.0), Sprite::new(region).with_anchor(Vec2::ZERO));
    let picture = show(&mut stage, &scene);
    for (x, y) in (0..5).flat_map(|x| (0..3).map(move |y| (x, y))) {
        assert_eq!(picture.pixel(10 + x, 20 + y), art.pixel(x, y), "{x}, {y}");
    }
    let outside = [(9, 20), (15, 20), (10, 19), (10, 23)];
    assert!(outside.iter().all(|&(x, y)| at(&picture, x, y) == PAPER));
}

#[test]
fn sprites_turn_clockwise_around_their_anchor_and_flip() {
    let mut stage = stage();
    let region = load(&mut stage, Filter::Nearest, &[&quarters(8)])[0];
    let sprite = Sprite::new(region);
    let corners = |sprite: Sprite, stage: &mut Stage| {
        let mut scene = Scene::new();
        scene.sprite((20.0, 20.0), sprite);
        let picture = show(stage, &scene);
        [(18, 18), (22, 18), (18, 22), (22, 22)].map(|(x, y)| at(&picture, x, y))
    };
    assert_eq!(corners(sprite, &mut stage), [RED, GREEN, BLUE, INK]);
    let turned = sprite.with_angle(FRAC_PI_2);
    assert_eq!(corners(turned, &mut stage), [BLUE, RED, INK, GREEN]);
    let across = Sprite {
        flip_x: true,
        ..sprite
    };
    assert_eq!(corners(across, &mut stage), [GREEN, RED, INK, BLUE]);
    let down = Sprite {
        flip_y: true,
        ..sprite
    };
    assert_eq!(corners(down, &mut stage), [BLUE, INK, RED, GREEN]);
    // Hanging from its top left corner, a quarter turn swings it to the left.
    let hung = sprite.with_anchor((0.0, 0.0)).with_angle(FRAC_PI_2);
    assert_eq!(corners(hung, &mut stage), [PAPER, PAPER, RED, PAPER]);
}

#[test]
fn stretched_cells_never_show_their_neighbors() {
    let mut stage = stage();
    let sheet = Image::painted(
        12,
        4,
        |at| if at.x < 4.0 || at.x > 8.0 { RED } else { BLUE },
    );
    let region = load(&mut stage, Filter::Linear, &[&sheet.unwrap()])[0];
    let mut scene = Scene::new();
    let cell = Sprite::new(region.cell(4, 4, 1)).with_size((60.0, 60.0));
    scene.sprite((32.0, 32.0), cell);
    // The same through a free quad.
    let corner = |x: f32, y: f32| Corner {
        at: vec2(x * 60.0, y * 60.0),
        texel: vec2(x, y) * 4.0,
        color: PAPER,
    };
    let picture = show(&mut stage, &scene);
    scene.clear();
    scene.quad(
        Some(region.cell(4, 4, 1)),
        [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ],
    );
    let quad = show(&mut stage, &scene);
    for (x, y) in (2..60).map(|x| (x, 2)).chain((2..60).map(|y| (2, y))) {
        assert_eq!(
            (at(&picture, x, y), at(&quad, x - 2, y - 2)),
            (BLUE, BLUE),
            "{x}, {y}"
        );
    }
}

#[test]
fn soft_edges_blend_without_dark_or_light_rims() {
    let mut stage = stage();
    let art = Image::painted(8, 8, |at| {
        if at.x < 4.0 {
            RED
        } else {
            Color::rgba(0, 0, 0, 0)
        }
    });
    let region = load(&mut stage, Filter::Linear, &[&art.unwrap()])[0];
    let mut scene = Scene::new();
    scene.sprite((32.0, 32.0), Sprite::new(region).with_size((64.0, 64.0)));
    let picture = show(&mut stage, &scene);
    // Red fading into white never loses red.
    assert!((0..64).all(|x| at(&picture, x, 32).r == 255));
    assert_eq!(at(&picture, 60, 32), PAPER);
    scene.clear();
    scene.sprite(
        (32.0, 32.0),
        Sprite::new(region)
            .with_size((64.0, 64.0))
            .with_tint(PAPER.faded(0.5)),
    );
    let half = at(&show(&mut stage, &scene), 4, 32);
    assert!(half.r == 255 && half.g.abs_diff(127) <= 1, "{half:?}");
}

#[test]
fn shapes_cover_what_their_measures_say() {
    let inked = |image: &Image, x: i32, y: i32| at(image, (32 + x) as u32, (32 + y) as u32).r < 128;
    let shape = |shape: Shape| drawn(|scene| scene.shape((32.0, 32.0), shape));
    let circle = shape(Shape::circle(20.0, INK));
    assert!(inked(&circle, 18, 0) && inked(&circle, 13, 13) && !inked(&circle, 15, 15));
    let oval = shape(Shape::ellipse((50.0, 20.0), INK).with_angle(FRAC_PI_2));
    assert!(inked(&oval, 0, 23) && !inked(&oval, 11, 0) && inked(&oval, 8, 0));
    let triangle = shape(Shape::polygon(3, 20.0, INK));
    assert!(inked(&triangle, 0, -17) && !inked(&triangle, 0, 11));
    assert!(inked(&triangle, 14, 8) && !inked(&triangle, 14, -5));
    let diamond = shape(Shape::polygon(4, 20.0, INK));
    assert!(inked(&diamond, 17, 0) && !inked(&diamond, 12, 12));
    let round = shape(Shape::rect((40.0, 40.0), INK).with_corner(20.0));
    let ring = Shape::ring(20.0, 4.0, INK);
    assert_eq!(ring.with_corner(20.0), ring, "only rectangles have corners");
    assert!(!inked(&round, 17, 17) && inked(&round, 17, 0));
    let hand = shape(
        Shape::rect((4.0, 30.0), INK)
            .with_anchor((0.5, 1.0))
            .with_angle(FRAC_PI_2),
    );
    assert!(inked(&hand, 27, 0) && !inked(&hand, 0, -20) && !inked(&hand, -4, 0));
}

#[test]
fn arcs_start_at_twelve_and_run_clockwise() {
    let arc = |turns: std::ops::Range<f32>| {
        let image = drawn(|scene| scene.shape((32.0, 32.0), Shape::arc(20.0, 6.0, turns, INK)));
        // One, two, four, five, seven, eight, ten and eleven o'clock, in the middle of the ring.
        [30.0f32, 60.0, 120.0, 150.0, 210.0, 240.0, 300.0, 330.0].map(|degrees| {
            let spot = Vec2::from_angle(degrees.to_radians() - FRAC_PI_2) * 17.0 + 32.0;
            u8::from(at(&image, spot.x as u32, spot.y as u32).r < 128)
        })
    };
    assert_eq!(arc(0.0..0.25), [1, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(arc(0.0..0.75), [1, 1, 1, 1, 1, 1, 0, 0]);
    assert_eq!(arc(0.75..1.25), [1, 1, 0, 0, 0, 0, 1, 1]);
    assert_eq!(arc(-0.25..0.0), [0, 0, 0, 0, 0, 0, 1, 1]);
    assert_eq!(arc(0.3..0.3), [0; 8]);
    assert_eq!(arc(0.0..1.0), [1; 8]);
    let ring = drawn(|scene| scene.shape((32.0, 32.0), Shape::ring(20.0, 6.0, INK)));
    assert_eq!((at(&ring, 32, 32), at(&ring, 32, 28)), (PAPER, PAPER));
    // No seam where a full ring closes, at the top or bottom.
    assert_eq!((at(&ring, 32, 15), at(&ring, 31, 49)), (INK, INK));
}

#[test]
fn borders_lie_inside_and_leave_the_fill() {
    let image = drawn(|scene| {
        let shape = Shape::rect((40.0, 20.0), RED).with_border(3.0, BLUE);
        scene.shape((32.0, 32.0), shape);
    });
    let row: Vec<_> = (11..18).map(|x| at(&image, x, 32)).collect();
    assert_eq!(row, [PAPER, BLUE, BLUE, BLUE, RED, RED, RED]);
    let hollow = drawn(|scene| {
        let shape = Shape::circle(20.0, Color::TRANSPARENT).with_border(3.0, INK);
        scene.shape((32.0, 32.0), shape);
    });
    assert_eq!((at(&hollow, 32, 32), at(&hollow, 32, 13)), (PAPER, INK));
}

#[test]
fn panels_and_level_lines_meet_without_seams() {
    let image = drawn(|scene| {
        let shade = INK.faded(0.5);
        scene.panel(Rect::new(0.0, 0.0, 20.3, 40.0), 0.0, shade);
        scene.panel(Rect::new(20.3, 0.0, 20.0, 40.0), 0.0, shade);
        scene.line((0.0, 50.0), (64.0, 50.0), 0.2, INK);
    });
    let row: Vec<_> = (0..40).map(|x| at(&image, x, 10)).collect();
    assert!(row.iter().all(|&pixel| pixel == row[0]), "{row:?}");
    let lines = (45..55).filter(|&y| at(&image, 30, y) == INK).count();
    assert_eq!(lines, 1, "a hairline is one pixel, not none");
}

#[test]
fn strokes_have_their_width_and_smooth_edges_at_any_scale() {
    let mut scene = Scene::new();
    let unit = 0.001;
    let points = [(5.0, 10.0), (50.0, 10.0), (50.0, 55.0)].map(|p| Vec2::from(p) * unit);
    scene.stroke(&points, 6.0 * unit, INK);
    let mut stage = stage();
    stage.frame(0.0, &mut |frame| {
        let world = Rect::new(0.0, 0.0, 64.0 * unit, 64.0 * unit);
        let camera = Camera::new(world, frame.screen.bounds());
        frame.graphics.window(PAPER).draw(&scene, camera);
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    let column: Vec<_> = (5..15).map(|y| at(&image, 30, y).r).collect();
    assert_eq!(column, [255, 255, 0, 0, 0, 0, 0, 0, 255, 255]);
    let row: Vec<_> = (45..55).map(|x| at(&image, x, 40).r).collect();
    assert_eq!(row, [255, 255, 0, 0, 0, 0, 0, 0, 255, 255]);
    assert_eq!(
        (at(&image, 52, 7), at(&image, 53, 7)),
        (INK, PAPER),
        "a pointed corner"
    );
    let slanted = drawn(|scene| scene.stroke(&[vec2(5.0, 5.0), vec2(60.0, 40.0)], 5.0, INK));
    let soft = slanted
        .pixels()
        .chunks_exact(4)
        .filter(|p| (30..225).contains(&p[0]))
        .count();
    assert!(soft > 50, "{soft} soft pixels");
}

#[test]
fn quads_blend_their_corner_colors() {
    let image = drawn(|scene| {
        let corner = |x, y, color| Corner {
            at: vec2(x, y),
            texel: Vec2::ZERO,
            color,
        };
        scene.quad(
            None,
            [
                corner(0.0, 0.0, INK),
                corner(64.0, 0.0, RED),
                corner(64.0, 64.0, RED),
                corner(0.0, 64.0, INK),
            ],
        );
        scene.triangle([vec2(0.0, 64.0), vec2(20.0, 64.0), vec2(0.0, 44.0)], GREEN);
    });
    assert!(at(&image, 32, 10).r.abs_diff(129) <= 2);
    assert_eq!(
        (at(&image, 2, 60), at(&image, 18, 46)),
        (GREEN, Color::rgb(at(&image, 18, 46).r, 0, 0))
    );
}

#[test]
fn groups_move_fade_clip_and_reorder() {
    let square =
        |scene: &mut Scene, color| scene.panel(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, color);
    let image = drawn(|scene| {
        let zoomed = Group {
            offset: vec2(5.0, 0.0),
            scale: 2.0,
            around: vec2(10.0, 10.0),
            ..Group::default()
        };
        // (0, 0) lies 10 before `around`, so it lands at 10 - 20 + 5.
        scene.group(zoomed, |scene| square(scene, RED));
        let nested = Group {
            offset: vec2(20.0, 20.0),
            opacity: 0.5,
            ..Group::default()
        };
        scene.group(nested, |scene| {
            scene.group(nested, |scene| square(scene, INK));
        });
        let list = Group {
            offset: vec2(0.0, 45.0),
            clip: Some(Rect::new(2.0, 50.0, 4.0, 3.0)),
            ..Group::default()
        };
        scene.group(list, |scene| square(scene, BLUE));
    });
    assert_eq!(
        [at(&image, 14, 9), at(&image, 15, 9), at(&image, 14, 10)],
        [RED, PAPER, PAPER]
    );
    assert!(
        at(&image, 45, 45).r.abs_diff(191) <= 1,
        "a quarter of black"
    );
    let blue: Vec<_> = (0..64 * 64)
        .filter(|i| at(&image, i % 64, i / 64) == BLUE)
        .collect();
    assert_eq!(blue.len(), 12);
    assert_eq!(blue[0], 50 * 64 + 2);

    let ordered = drawn(|scene| {
        scene.group(Group::ordered(1), |scene| {
            // Far above everything inside, but still inside.
            scene.group(Group::ordered(99), |scene| square(scene, RED));
        });
        scene.group(Group::ordered(2), |scene| square(scene, GREEN));
        square(scene, BLUE);
        scene.group(Group::ordered(-1), |scene| {
            scene.group(
                Group {
                    offset: vec2(5.0, 0.0),
                    ..Group::default()
                },
                |scene| square(scene, INK),
            );
        });
    });
    assert_eq!([at(&ordered, 2, 2), at(&ordered, 12, 2)], [GREEN, INK]);
}

/// Neighbors that differ in the camera, the picture, the clip or the kind alone. A backend that
/// forgets to send one of them paints the second like the first.
#[test]
fn draw_calls_that_differ_in_one_thing_stay_apart() {
    let mut stage = stage();
    let small = load(&mut stage, Filter::Nearest, &[&quarters(8)])[0];
    let wide = Image::filled(32, 16, GREEN).unwrap();
    let large = load(&mut stage, Filter::Linear, &[&wide, &quarters(8)])[1];
    let effect = "vec4 effect(vec2 uv) { return vec4(params.x, 0.0, 0.0, 1.0) * picture(uv).a; }";
    let effect = stage.graphics().load_effect("red", effect).unwrap();
    let (mut one, mut many) = (Scene::new(), Scene::new());
    one.sprite((8.0, 8.0), Sprite::new(small));
    let sprite = |region| Sprite::new(region);
    many.sprite((8.0, 40.0), sprite(small));
    many.sprite((24.0, 40.0), sprite(large));
    many.sprite((40.0, 40.0), sprite(small));
    many.stroke(&[vec2(52.0, 40.0), vec2(60.0, 40.0)], 8.0, INK);
    many.sprite((8.0, 56.0), sprite(small));
    many.sprite((24.0, 56.0), sprite(large));
    many.sprite((24.0, 56.0), sprite(large).with_effect(effect, [1.0; 4]));
    for (x, width) in [(36.0, 4.0), (40.0, 2.0)] {
        let clip = Group {
            clip: Some(Rect::new(x, 52.0, width, 8.0)),
            ..Group::default()
        };
        many.group(clip, |scene| scene.sprite((40.0, 56.0), sprite(small)));
    }
    stage.frame(0.0, &mut |frame| {
        let camera = frame.screen.camera();
        let mut window = frame.graphics.window(PAPER);
        window.draw(&one, camera);
        let moved = Rect::new(-16.0, 0.0, 64.0, 64.0);
        window.draw(&one, Camera::new(moved, camera.viewport));
        window.draw(&many, camera);
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    let corners = |x: u32, y: u32| {
        [(0, 0), (3, 0), (0, 3), (3, 3)]
            .map(|(right, down)| at(&image, x - 2 + right, y - 2 + down))
    };
    let art = [RED, GREEN, BLUE, INK];
    for (x, y) in [(8, 8), (24, 8), (8, 40), (24, 40), (40, 40), (8, 56)] {
        assert_eq!(corners(x, y), art, "at {x}, {y}");
    }
    assert_eq!(corners(40, 8), [PAPER; 4]);
    assert_eq!(corners(56, 40), [INK; 4], "the stroke");
    assert_eq!(corners(24, 56), [RED; 4], "the effect");
    let row: Vec<_> = (35..46).map(|x| at(&image, x, 54)).collect();
    let mut clipped = vec![PAPER];
    clipped.extend([RED; 4]);
    clipped.extend([GREEN; 2]);
    clipped.extend([PAPER; 4]);
    assert_eq!(row, clipped, "two clips side by side");
}

/// Random items of every kind in one sorted scene look like a scene for each, drawn in order.
#[test]
fn a_sorted_scene_equals_its_items_drawn_one_by_one() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let mut stage = stage();
    let old = Image::filled(8, 8, RED).unwrap();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let gone = atlas.add(&old).unwrap();
    let loaded = stage.graphics().load(atlas).unwrap();
    stage.graphics().unload(loaded);
    let arts = [
        load(&mut stage, Filter::Nearest, &[&quarters(8)])[0],
        load(&mut stage, Filter::Linear, &[&quarters(12)])[0],
        gone,
    ];
    let mut seed = 99u32;
    let mut random = |most: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % most
    };
    for round in 0..40 {
        let mut items: Vec<_> = (0..30)
            .map(|_| {
                let clip = match random(4) {
                    0 => Some(Rect::new(8.0, 8.0, 30.0, 40.0)),
                    1 => Some(Rect::new(90.0, 0.0, 9.0, 9.0)),
                    _ => None,
                };
                let at = vec2(random(64) as f32, random(64) as f32);
                (random(6) as i32 - 2, clip, random(6) as usize, at)
            })
            .collect();
        let draw = |scene: &mut Scene, kind: usize, at: Vec2| match kind {
            0..=2 => scene.sprite(at, Sprite::new(arts[kind])),
            3 => scene.shape(at, Shape::ring(9.0, 3.0, GREEN)),
            4 => scene.text(&font, "ox", at, 14.0, INK),
            _ => scene.stroke(&[at, at + 9.0], 3.0, BLUE),
        };
        let mut sorted = Scene::new();
        for &(order, clip, kind, at) in &items {
            let group = Group {
                clip,
                ..Group::ordered(order)
            };
            sorted.group(group, |scene| draw(scene, kind, at));
        }
        items.sort_by_key(|item| item.0);
        let single = items.iter().map(|&(_, clip, kind, at)| {
            let mut scene = Scene::new();
            let group = Group {
                clip,
                ..Group::default()
            };
            scene.group(group, |scene| draw(scene, kind, at));
            scene
        });
        let single: Vec<_> = single.collect();
        let sorted = show(&mut stage, &sorted);
        stage.frame(0.0, &mut |frame| {
            let camera = frame.screen.camera();
            let mut window = frame.graphics.window(PAPER);
            single.iter().for_each(|scene| window.draw(scene, camera));
            Flow::Wait
        });
        let plain = stage.picture().unwrap();
        assert!(sorted == plain, "round {round}");
    }
}

#[test]
fn items_after_a_sorted_group_stay_on_top_and_whole() {
    let mut stage = stage();
    let art = load(&mut stage, Filter::Nearest, &[&quarters(8)])[0];
    let mut scene = Scene::new();
    scene.group(Group::default(), |scene: &mut Scene| {
        scene.group(Group::ordered(5), |scene| {
            scene.sprite((10.0, 10.0), Sprite::new(art))
        });
        scene.panel(Rect::new(6.0, 6.0, 8.0, 8.0), 0.0, INK);
    });
    scene.sprite((40.0, 40.0), Sprite::new(art));
    let image = show(&mut stage, &scene);
    assert_eq!(
        [at(&image, 8, 8), at(&image, 38, 38), at(&image, 42, 38)],
        [RED, RED, GREEN]
    );
}

#[test]
fn cameras_map_the_world_onto_their_viewport_and_clip_to_it() {
    let mut scene = Scene::new();
    scene.panel(Rect::new(-100.0, -100.0, 200.0, 200.0), 0.0, RED);
    scene.panel(Rect::new(10.0, 5.0, 1.0, 1.0), 0.0, BLUE);
    let mut stage = stage();
    stage.screen().scale = 2.0;
    stage.frame(0.0, &mut |frame| {
        let camera = Camera::new(
            Rect::new(9.0, 4.0, 4.0, 4.0),
            Rect::new(8.0, 16.0, 32.0, 32.0),
        );
        frame.graphics.window(PAPER).draw(&scene, camera);
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    assert_eq!((image.width(), image.height()), (128, 128));
    // One world unit is 8 points or 16 pixels; the viewport starts at pixel (16, 32).
    let row: Vec<_> = [15, 16, 31, 32, 47, 48, 79, 80]
        .map(|x| at(&image, x, 50))
        .to_vec();
    assert_eq!(row, [PAPER, RED, RED, BLUE, BLUE, RED, RED, PAPER]);
    assert_eq!(
        [at(&image, 20, 31), at(&image, 20, 95), at(&image, 20, 96)],
        [PAPER, RED, PAPER]
    );
}

#[test]
fn removing_an_overlay_that_filled_a_culled_block_reveals_the_level_immediately() {
    let mut stage = Stage::new(8., 8.).unwrap();
    let area = stage.screen().bounds();
    let (mut level, mut overlay) = (Scene::new(), Scene::new());
    for _ in 0..64 {
        level.panel(area, 0., RED);
        overlay.panel(area, 0., BLUE);
    }
    for _ in 0..64 {
        level.panel(area.translated((64., 0.)), 0., GREEN);
    }
    // The overlay shares the level's batch and replaces exactly as many instances
    // as culling removed. The batch length alone cannot tell these frames apart.
    for (covered, expected) in [(false, RED), (true, BLUE), (false, RED)] {
        stage.frame(0., &mut |frame| {
            let camera = frame.screen.camera();
            let mut window = frame.graphics.window(INK);
            window.draw(&level, camera);
            if covered {
                window.draw(&overlay, camera);
            }
            Flow::Wait
        });
        assert_eq!(at(&stage.picture().unwrap(), 4, 4), expected);
    }
}

#[test]
fn split_cameras_apply_sprite_then_shader_then_palette_before_the_hud_and_window() {
    let mut stage = Stage::new(9., 4.).unwrap();
    stage.screen().scale = 2.;
    let g = stage.graphics();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let tile = atlas
        .add_indexed(4, 1, &[0, 0, 0, 1], None, &[INK, BLUE])
        .unwrap();
    g.load(atlas).unwrap();
    let paint = g.create_palette(&[INK, BLUE]).unwrap();
    g.set_palette_slot(paint, 0, RED).unwrap();
    let mono = g.create_palette(&[INK, PAPER]).unwrap();
    let swap = g.create_palette(&[BLUE]).unwrap();
    g.set_palette_color(swap, BLUE, GREEN).unwrap();
    let fx = g
        .load_effect(
            "exchange",
            "vec4 effect(vec2 uv) {
        vec4 c = picture(uv); return mix(c, c.bgra, params.w);
    }",
        )
        .unwrap();
    let mut scene = Scene::new();
    scene.sprite((12., 5.5), Sprite::new(tile).with_palette(paint));
    let mut hud = Scene::new();
    hud.panel(Rect::new(1., 1., 4., 0.5), 0., BLUE);
    let view = |x| Camera::new(Rect::new(10., 5., 4., 2.), Rect::new(x, 1., 4., 2.));
    let left = view(-1.).with_palette(ScreenPalette::NearestOklab(mono));
    let right = view(4.).with_palette(ScreenPalette::Replace(swap));
    let draw = |stage: &mut Stage, strength, capture| {
        let mut photo = None;
        stage.frame(0., &mut |f| {
            let mut window = f.graphics.window(RED);
            window.draw(&scene, left);
            window.draw(&scene, right.with_effect(fx, [0., 0., 0., strength]));
            window.draw(&hud, f.screen.camera());
            if capture {
                photo = Some(f.graphics.capture_window().unwrap());
            }
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        if let Some(photo) = photo {
            assert_eq!(photo, image);
        }
        image
    };
    let row = |image: &Image| [0, 3, 4, 5, 6, 7, 8, 13, 14, 15, 16].map(|x| at(image, x, 3));
    let first = draw(&mut stage, 1., true);
    assert_eq!(
        row(&first),
        [PAPER, PAPER, INK, INK, RED, RED, GREEN, GREEN, RED, RED, RED]
    );
    assert_eq!([2, 6, 9].map(|x| at(&first, x, 2)), [BLUE; 3]);
    assert_eq!([0, 12].map(|x| at(&first, x, 4)), [RED; 2]);
    assert_eq!(draw(&mut stage, 1., false), first);
    assert!(!stage.painted());
    assert_eq!(at(&draw(&mut stage, 0., false), 14, 3), GREEN);
    stage.graphics().set_palette_slot(swap, 0, PAPER).unwrap();
    assert_eq!(at(&draw(&mut stage, 0., false), 14, 3), PAPER);
    let screen = stage.graphics().create_palette(&[PAPER, BLUE]).unwrap();
    stage.graphics().set_palette_slot(screen, 0, INK).unwrap();
    stage.graphics().set_palette_slot(screen, 1, GREEN).unwrap();
    stage
        .graphics()
        .set_screen_palette(Some(ScreenPalette::Replace(screen)))
        .unwrap();
    let mapped = draw(&mut stage, 0., true);
    assert_eq!(
        [at(&mapped, 0, 3), at(&mapped, 14, 3), at(&mapped, 5, 2)],
        [INK, INK, GREEN]
    );
    stage.graphics().set_screen_palette(None).unwrap();
    stage.graphics().destroy_palette(swap);
    assert_eq!(at(&draw(&mut stage, 1., false), 8, 3), BLUE);
}

#[test]
fn a_scene_above_a_processed_view_stays_current_while_either_changes() {
    let mut stage = Stage::new(12., 2.).unwrap();
    let dim = stage
        .graphics()
        .load_effect(
            "dim",
            "vec4 effect(vec2 uv) { return vec4(picture(uv).rgb * params.x, 1.0); }",
        )
        .unwrap();
    let (mut world, mut hud) = (Scene::new(), Scene::new());
    world.panel(Rect::new(0., 0., 4., 2.), 0., PAPER);
    let half = Color::rgb(128, 128, 128);
    let copy = |x, value| {
        Camera::new(Rect::new(0., 0., 4., 2.), Rect::new(x, 0., 4., 2.))
            .with_effect(dim, [value; 4])
    };
    for (width, strength, paint, expected) in [
        (4., 1., RED, [PAPER, RED, PAPER]),
        (4., 1., BLUE, [PAPER, BLUE, PAPER]),
        (4., 0.502, BLUE, [half, BLUE, half]),
        (3., 0.502, BLUE, [half, BLUE, INK]),
        (4., 1., RED, [PAPER, RED, PAPER]),
    ] {
        hud.clear();
        hud.panel(Rect::new(2., 0., 1., 2.), 0., paint);
        for repeated in [false, true] {
            stage.frame(0.1, &mut |frame| {
                let area = Rect::new(0., 0., width, 2.);
                let view = Camera::new(area, area).with_effect(dim, [strength; 4]);
                let full = frame.screen.camera();
                let mut window = frame.graphics.window(INK);
                window.draw(&world, view);
                // Equal-sized cached views change independently: shader parameters vs content.
                window.draw_cached_effect(&world, copy(4., strength));
                let combined = copy(8., 1.);
                window.draw_cached_effect(&world, combined);
                window.draw_cached_effect(&hud, combined);
                window.draw(&hud, full);
                // Applying the opaque effect to the HUD alone would turn x=9 black.
                if !repeated {
                    let capture = frame.graphics.capture_window().unwrap();
                    assert_eq!(
                        [7, 9, 10].map(|x| at(&capture, x, 1)),
                        [expected[0], PAPER, paint]
                    );
                }
                Flow::Wait
            });
            assert_eq!(stage.painted(), !repeated);
            let image = stage.picture().unwrap();
            assert_eq!([1, 2, 3].map(|x| at(&image, x, 1)), expected);
            assert_eq!(
                [7, 9, 10].map(|x| at(&image, x, 1)),
                [expected[0], PAPER, paint]
            );
        }
    }
}

#[test]
fn consecutive_camera_draws_map_blended_pixels_together_on_a_target() {
    let mut stage = stage();
    let g = stage.graphics();
    let t = g.create_target(4, 1, Filter::Nearest).unwrap();
    let pink = Color::hex(0xff8080);
    let palette = g.create_palette(&[pink, RED]).unwrap();
    g.set_palette_slot(palette, 0, GREEN).unwrap();
    g.set_palette_slot(palette, 1, BLUE).unwrap();
    let area = Rect::new(0., 0., 4., 1.);
    let camera = Camera::new(area, area);
    let mapped = camera.with_palette(ScreenPalette::Replace(palette));
    let mut base = Scene::new();
    base.sprite(area.center(), Sprite::new(t.region())); // No feedback through a camera.
    base.panel(Rect::new(0., 0., 2., 1.), 0., RED);
    let mut light = Scene::new();
    light.panel(Rect::new(1., 0., 1., 1.), 0., PAPER.faded(0.5));
    let mut overlay = Scene::new();
    overlay.panel(Rect::new(2., 0., 1., 1.), 0., RED);
    for clear in [PAPER, pink] {
        let mut target = g.target(t, clear);
        target.draw(&base, mapped);
        target.draw(&light, mapped);
        target.draw(&overlay, camera);
        let image = g.capture(t).unwrap();
        assert_eq!(
            [0, 1, 2, 3].map(|x| at(&image, x, 0)),
            [BLUE, GREEN, RED, clear]
        );
    }
    g.destroy_palette(palette);
    g.target(t, PAPER).draw(&base, mapped);
    assert_eq!(at(&g.capture(t).unwrap(), 0, 0), RED);
    g.destroy_target(t);
}

#[test]
fn camera_shaders_sample_local_pixels_and_refresh_when_only_params_or_size_change() {
    let mut stage = Stage::new(8., 4.).unwrap();
    let shader = stage
        .graphics()
        .load_effect(
            "offset",
            "vec4 effect(vec2 uv) {
        return picture(uv + params.xy / size);
    }",
        )
        .unwrap();
    let mut scene = Scene::new();
    scene.panel(Rect::new(0., 0., 2., 2.), 0., RED);
    scene.panel(Rect::new(2., 0., 2., 2.), 0., GREEN);
    let draw = |stage: &mut Stage, shift| {
        stage.frame(0., &mut |f| {
            let area = Rect::new(0., 0., 4., 2.);
            let camera = Camera::new(area, area.translated((1., 1.)))
                .with_effect(shader, [shift, 0., 0., 0.]);
            f.graphics.window(BLUE).draw(&scene, camera);
            Flow::Wait
        });
        stage.picture().unwrap()
    };
    // A previously empty draw has no batches to reuse for the camera layer.
    for _ in 0..2 {
        assert_eq!(at(&show(&mut stage, &Scene::new()), 2, 1), PAPER);
    }
    let a = draw(&mut stage, 0.);
    assert_eq!(draw(&mut stage, 0.), a);
    assert!(!stage.painted());
    let b = draw(&mut stage, 1.);
    assert_eq!(
        [at(&a, 2, 1), at(&b, 2, 1), at(&b, 4, 1), at(&b, 5, 1)],
        [RED, GREEN, GREEN, BLUE]
    );
    stage.screen().scale = 2.;
    let c = draw(&mut stage, 1.);
    assert_eq!(
        [4, 5, 9, 10].map(|x| at(&c, x, 2)),
        [RED, GREEN, GREEN, BLUE]
    );
    assert_eq!(at(&show(&mut stage, &scene), 5, 2), GREEN);
}

#[test]
fn monotron_shades_the_picture_and_keeps_the_background_visible() {
    use oxirea::monotron::{CRT, LCD, PRINT};

    let mut stage = stage();
    let mut scene = Scene::new();
    scene.panel(Rect::new(0., 0., 8., 5.), 0., PAPER);
    scene.panel(Rect::new(0., 5., 8., 1.), 0., PAPER.faded(0.5));
    let mut draw = |shader, grid| {
        let effect = stage.graphics().load_effect("display", shader).unwrap();
        stage.frame(0., &mut |frame| {
            let view = Camera::new(Rect::new(0., 0., 8., 8.), frame.screen.bounds());
            frame
                .graphics
                .window(Color::TRANSPARENT)
                .draw(&scene, view.with_effect(effect, grid));
            Flow::Wait
        });
        stage.picture().unwrap()
    };
    for shader in [CRT, LCD, PRINT] {
        let image = draw(shader, [8., 8., 0., 0.]);
        assert_eq!(at(&image, 32, 44).a, 128);
        assert_eq!(at(&image, 32, 60), Color::TRANSPARENT);
        let native = draw(shader, [0.; 4]);
        assert_eq!(native, draw(shader, [64., 64., 0., 0.]));
        assert_eq!(native, draw(shader, [8., 0., 0., 0.]));
        assert_ne!(image, native);
    }

    let grid = [8., 8., 0., 0.];
    let crt = draw(CRT, grid);
    assert_eq!(at(&crt, 0, 0), INK);
    // At the dim edge of a scanline the mask should alternate red, green and blue.
    let [r, g, b] = [30, 31, 32].map(|x| at(&crt, x, 24));
    assert!(r.r > r.g && g.g > g.b && b.b > b.r);
    let green = at(&draw(LCD, grid), 27, 27);
    assert!(green.g > green.r && green.r > green.b);
    let paper = at(&draw(PRINT, grid), 27, 27);
    assert!(paper.r > paper.g && paper.g > paper.b);
}

#[test]
fn targets_are_upright_feed_each_other_and_never_themselves() {
    let mut stage = stage();
    let art = load(&mut stage, Filter::Nearest, &[&quarters(8)])[0];
    let small = stage
        .graphics()
        .create_target(8, 8, Filter::Nearest)
        .unwrap();
    let large = stage
        .graphics()
        .create_target(16, 16, Filter::Nearest)
        .unwrap();
    let (mut inner, mut outer, mut page) = (Scene::new(), Scene::new(), Scene::new());
    inner.sprite((4.0, 4.0), Sprite::new(art));
    inner.sprite((4.0, 4.0), Sprite::new(small.region()).with_tint(INK));
    outer.sprite(
        (8.0, 8.0),
        Sprite::new(small.region()).with_size((16.0, 16.0)),
    );
    page.sprite(
        (32.0, 32.0),
        Sprite::new(large.region()).with_size((64.0, 64.0)),
    );
    let area = |edge: f32| Rect::new(0.0, 0.0, edge, edge);
    stage.frame(0.0, &mut |frame| {
        let graphics = &mut *frame.graphics;
        graphics
            .target(small, PAPER)
            .draw(&inner, Camera::new(area(8.0), area(8.0)));
        graphics
            .target(large, PAPER)
            .draw(&outer, Camera::new(area(16.0), area(16.0)));
        graphics.window(PAPER).draw(&page, frame.screen.camera());
        Flow::Wait
    });
    let image = stage.picture().unwrap();
    let corners = [(2, 2), (60, 2), (2, 60), (60, 60)].map(|(x, y)| at(&image, x, y));
    assert_eq!(corners, [RED, GREEN, BLUE, INK]);
    let copy = stage.graphics().capture(small).unwrap();
    assert_eq!(copy, quarters(8));
}

#[test]
fn targets_have_a_size_the_gpu_can_hold_and_end_when_told() {
    let mut stage = stage();
    let graphics = stage.graphics();
    for (width, height) in [(0, 4), (4, 0), (1 << 20, 4), (4, 1 << 20)] {
        let result = graphics.create_target(width, height, Filter::Nearest);
        assert!(
            matches!(result, Err(GraphicsError::Size { width: w, height: h, limit })
                if (w, h) == (width, height) && limit >= 8192),
            "{result:?}"
        );
    }
    let mut target = graphics.create_target(4, 4, Filter::Nearest).unwrap();
    let stale = target;
    assert!(graphics.resize_target(&mut target, 0, 4).is_err());
    graphics.resize_target(&mut target, 4, 4).unwrap();
    assert_eq!(
        target, stale,
        "neither a bad size nor the same one changes it"
    );
    graphics.resize_target(&mut target, 2, 2).unwrap();
    let area = Rect::new(0.0, 0.0, 4.0, 4.0);
    let mut scene = Scene::new();
    scene.panel(area, 0.0, RED);
    // The old name neither frees nor paints its successor.
    graphics.destroy_target(stale);
    graphics
        .target(stale, RED)
        .draw(&scene, Camera::new(area, area));
    let clean = graphics.capture(target).unwrap();
    assert!(clean.pixels().iter().all(|&byte| byte == 0));
    // Asking twice in a frame starts over.
    graphics
        .target(target, RED)
        .draw(&scene, Camera::new(area, area));
    graphics.target(target, GREEN);
    let green = graphics.capture(target).unwrap();
    assert_eq!(green, Image::filled(2, 2, GREEN).unwrap());
    let mut gone = stale;
    let resized = graphics.resize_target(&mut gone, 9, 9);
    assert_eq!(resized, Err(GraphicsError::TargetGone));
}

#[test]
fn half_transparent_targets_keep_their_colors() {
    let mut stage = stage();
    let mut target = stage
        .graphics()
        .create_target(4, 4, Filter::Nearest)
        .unwrap();
    let mut scene = Scene::new();
    scene.panel(
        Rect::new(0.0, 0.0, 4.0, 4.0),
        0.0,
        Color::rgba(200, 100, 0, 128),
    );
    let area = Rect::new(0.0, 0.0, 4.0, 4.0);
    stage
        .graphics()
        .target(target, Color::TRANSPARENT)
        .draw(&scene, Camera::new(area, area));
    let copy = stage
        .graphics()
        .capture(target)
        .unwrap()
        .pixel(1, 1)
        .unwrap();
    assert!(
        copy.r.abs_diff(200) <= 1 && copy.g.abs_diff(100) <= 1 && copy.a == 128,
        "{copy:?}"
    );
    let before = target.region();
    stage.graphics().resize_target(&mut target, 6, 2).unwrap();
    assert_eq!(target.region().size(), vec2(6.0, 2.0));
    assert_ne!(target.region(), before);
    let empty = stage.graphics().capture(target).unwrap();
    assert!(empty.pixels().iter().all(|&byte| byte == 0));
    stage.graphics().destroy_target(target);
    assert_eq!(
        stage.graphics().capture(target),
        Err(GraphicsError::TargetGone)
    );
}

#[test]
fn text_stands_on_its_baseline_and_is_as_wide_as_measured() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let (text, size) = ("Lp|", 24.0);
    let metrics = font.measure(text, size);
    let mut scene = Scene::new();
    scene.text(&font, "L\n", (10.0, 40.0), size, INK);
    scene.text(&font, text, (10.0, 40.0), size, INK);
    let image = show(&mut stage(), &scene);
    let inked = |x: u32, y: u32| at(&image, x, y).r < 128;
    let rows: Vec<_> = (0..64).filter(|&y| (0..64).any(|x| inked(x, y))).collect();
    let columns: Vec<_> = (0..64).filter(|&x| (0..64).any(|y| inked(x, y))).collect();
    let near = |pixel: u32, exact: f32| (pixel as f32 - exact).abs() <= 1.5;
    assert!(near(rows[0], 40.0 - metrics.above), "{rows:?} {metrics:?}");
    assert!(
        near(rows[rows.len() - 1] + 1, 40.0 + metrics.below),
        "{rows:?} {metrics:?}"
    );
    assert!(columns[0] >= 10 && columns[columns.len() - 1] < 10 + metrics.width as u32 + 1);
    // An L has its foot at the bottom right.
    let foot = 10 + (font.measure("L", size).width * 0.6) as u32;
    assert!(inked(foot, 39) && !inked(foot, 25));
}

#[test]
fn letters_that_come_later_join_the_ones_already_known() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let mut stage = stage();
    let mut scene = Scene::new();
    let empty = show(&mut stage, &scene);
    scene.text(&font, " ", (4.0, 30.0), 24.0, INK);
    assert_eq!(show(&mut stage, &scene), empty);
    scene.text(&font, "a", (4.0, 30.0), 24.0, INK);
    show(&mut stage, &scene);
    scene.text(&font, " W", (20.0, 30.0), 24.0, INK);
    let grown = show(&mut stage, &scene);
    assert_eq!(grown, show(&mut self::stage(), &scene));
    assert!((30..64).any(|x| at(&grown, x, 20) == INK));
}

#[test]
fn letters_outlast_a_page_that_grows() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let (mut stage, mut word, mut others) = (stage(), Scene::new(), Scene::new());
    word.text(&font, "aW", (4.0, 40.0), 24.0, INK);
    let before = show(&mut stage, &word);
    // Force the glyph cache to grow beyond its initial 512 × 512 page.
    others.text(&font, "ABCDEFGHIJKLMNOPQRSTUVWXYZ", (0.0, 60.0), 200.0, INK);
    show(&mut stage, &others);
    assert_eq!(show(&mut stage, &word), before);
}

#[test]
fn huge_and_stretched_letters_keep_their_place() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let ink = |size: f32, world: Rect| {
        let mut scene = Scene::new();
        scene.text(&font, "I", (0.0, 0.0), size, INK);
        let mut stage = stage();
        stage.frame(0.0, &mut |frame| {
            let camera = Camera::new(world, frame.screen.bounds());
            frame.graphics.window(PAPER).draw(&scene, camera);
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        let dark = |&(x, y): &(u32, u32)| at(&image, x, y).r < 128;
        let dark: Vec<_> = (0..64 * 64)
            .map(|i| (i % 64, i / 64))
            .filter(dark)
            .collect();
        let columns = dark.iter().map(|&(x, _)| x);
        let rows = dark.iter().map(|&(_, y)| y);
        [
            columns.clone().min().unwrap(),
            columns.max().unwrap() + 1,
            rows.clone().min().unwrap(),
            rows.max().unwrap() + 1,
        ]
    };
    // An I is a plain bar, so its edges show where it is.
    let [left, right, top, bottom] = ink(64.0, Rect::new(0.0, -60.0, 64.0, 64.0));
    assert_eq!(bottom, 60);
    let wide = ink(64.0, Rect::new(0.0, -60.0, 32.0, 64.0));
    let near = |a: u32, b: u32| a.abs_diff(b) <= 2;
    assert!(
        near(wide[0], left * 2) && near(wide[1], right * 2),
        "{wide:?}"
    );
    assert!(near(wide[2], top) && near(wide[3], bottom), "{wide:?}");
    // 4096 pixels tall, far above what is rasterized. The view shows its lower left corner.
    let corner = [left as f32 * 64.0 - 32.0, -32.0];
    let huge = ink(4096.0, Rect::new(corner[0], corner[1], 64.0, 64.0));
    assert!(huge[1] == 64 && huge[2] == 0, "{huge:?}");
    assert!(huge[0] < 64 && near(huge[3], 32), "{huge:?}");
}

#[test]
fn nothing_is_drawn_where_nothing_can_be_seen() {
    let mut stage = stage();
    let art = load(&mut stage, Filter::Nearest, &[&quarters(8)])[0];
    let mut scene = Scene::new();
    assert!(scene.is_empty());
    scene.sprite((8.0, 8.0), Sprite::new(art.cell(8, 8, 1)));
    let corner = Corner {
        at: Vec2::ZERO,
        texel: Vec2::ZERO,
        color: INK,
    };
    scene.quad(Some(art.part(9, 0, 1, 1)), [corner; 4]);
    assert!(scene.is_empty(), "cells past the end of their sheet");
    let aside = Group {
        clip: Some(Rect::new(100.0, 0.0, 10.0, 10.0)),
        ..Group::default()
    };
    scene.group(aside, |scene| {
        scene.panel(Rect::new(0.0, 0.0, 200.0, 200.0), 0.0, INK)
    });
    assert_eq!(scene.len(), 1);
    assert_eq!(
        show(&mut stage, &scene),
        Image::filled(64, 64, PAPER).unwrap()
    );
    let everywhere = Rect::new(0.0, 0.0, 64.0, 64.0);
    scene.panel(everywhere, 0.0, INK);
    for (world, viewport) in [
        (everywhere, Rect::default()),
        (everywhere, Rect::new(70.0, 0.0, 9.0, 9.0)),
        (Rect::default(), everywhere),
    ] {
        stage.frame(0.0, &mut |frame| {
            let camera = Camera::new(world, viewport);
            frame.graphics.window(PAPER).draw(&scene, camera);
            Flow::Wait
        });
        let blank = Image::filled(64, 64, PAPER).unwrap();
        assert_eq!(stage.picture().unwrap(), blank, "{world:?} in {viewport:?}");
    }
}

#[test]
fn text_is_rasterized_for_the_pixels_it_covers() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    // The same 40 pixels tall letter from three different units.
    let letter = |size: f32, world: f32| {
        let mut scene = Scene::new();
        scene.text(&font, "R", vec2(0.1, 0.8) * world, size, INK);
        let mut stage = stage();
        stage.frame(0.0, &mut |frame| {
            let camera = Camera::new(Rect::new(0.0, 0.0, world, world), frame.screen.bounds());
            frame.graphics.window(PAPER).draw(&scene, camera);
            Flow::Wait
        });
        stage.picture().unwrap()
    };
    let plain = letter(40.0, 64.0);
    assert_eq!(plain, letter(0.625, 1.0));
    assert_eq!(plain, letter(4000.0, 6400.0));
}

#[test]
fn effects_see_only_their_picture_the_right_way_up() {
    let mut stage = stage();
    let red = Image::filled(8, 8, RED).unwrap();
    let regions = load(&mut stage, Filter::Linear, &[&red, &quarters(8), &red]);
    let show_uv = "vec4 effect(vec2 uv) { return vec4(uv, params.x, 1.0); }";
    let shift = "// Moves the picture by params.xy pixels.
vec4 effect(vec2 uv) {
    return picture(uv + params.xy / size);
}
";
    let graphics = stage.graphics();
    let show_uv = graphics.load_effect("uv", show_uv).unwrap();
    let shift_effect = graphics.load_effect("shift", shift).unwrap();
    assert_eq!(graphics.load_effect("shift", shift).unwrap(), shift_effect);
    let art = Sprite::new(regions[1]).with_size((32.0, 32.0));
    let mut scene = Scene::new();
    scene.sprite((16.0, 16.0), art.with_effect(show_uv, [1.0, 0.0, 0.0, 0.0]));
    // Two sets of parameters in one draw call.
    scene.sprite(
        (48.0, 16.0),
        art.with_effect(shift_effect, [4.0, 0.0, 0.0, 0.0]),
    );
    scene.sprite(
        (16.0, 48.0),
        art.with_effect(shift_effect, [0.0, 90.0, 0.0, 0.0]),
    );
    let half = art.with_tint(PAPER.faded(0.5));
    scene.sprite((48.0, 48.0), half.with_effect(shift_effect, [0.0; 4]));
    let image = show(&mut stage, &scene);
    let uv = at(&image, 24, 8);
    assert!(
        uv.r.abs_diff(195) <= 1 && uv.g.abs_diff(68) <= 1 && uv.b == 255,
        "{uv:?}"
    );
    // Shifted by half its width it shows its right half, then its own edge over and over.
    assert_eq!(
        [at(&image, 34, 2), at(&image, 62, 2), at(&image, 34, 30)],
        [GREEN, GREEN, INK]
    );
    assert_eq!([at(&image, 2, 34), at(&image, 30, 34)], [BLUE, INK]);
    assert!(at(&image, 34, 34).g.abs_diff(127) <= 1);
}

#[test]
fn an_effect_that_only_fails_as_a_whole_is_an_error_too() {
    let source = "in vec3 ghost;\nvec4 effect(vec2 uv) { return vec4(ghost, 1.0); }\n";
    let result = stage().graphics().load_effect("haunted", source);
    assert!(
        matches!(&result, Err(GraphicsError::Effect(error)) if error.contains("haunted")),
        "{result:?}"
    );
}

#[test]
fn a_broken_effect_names_its_line() {
    let mut stage = stage();
    let source = "// A comment.\nvec4 effect(vec2 uv) {\n    return picture(uv) * brightnes;\n}\n";
    let Err(GraphicsError::Effect(error)) = stage.graphics().load_effect("lamp.glsl", source)
    else {
        panic!("`brightnes` does not exist");
    };
    let line = error.contains(":3") || error.contains("(3)");
    assert!(
        error.contains("lamp.glsl") && error.contains("brightnes") && line,
        "{error}"
    );
}

#[test]
fn unloaded_pictures_vanish_and_never_become_others() {
    let mut stage = stage();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let old = atlas.add(&Image::filled(8, 8, RED).unwrap()).unwrap();
    let loaded = stage.graphics().load(atlas).unwrap();
    let mut scene = Scene::new();
    scene.sprite((8.0, 8.0), Sprite::new(old));
    scene.panel(Rect::new(20.0, 4.0, 8.0, 8.0), 0.0, INK);
    // One draw call paints free quads with and without a picture.
    let square = |x: f32| {
        [(0.0, 0.0), (8.0, 0.0), (8.0, 8.0), (0.0, 8.0)].map(|(right, down)| Corner {
            at: vec2(x + right, 20.0 + down),
            texel: vec2(right, down),
            color: PAPER,
        })
    };
    scene.quad(Some(old), square(4.0));
    scene.stroke(&[vec2(20.0, 24.0), vec2(28.0, 24.0)], 8.0, INK);
    let image = show(&mut stage, &scene);
    assert_eq!([at(&image, 8, 8), at(&image, 8, 24)], [RED, RED]);
    stage.graphics().unload(loaded);
    let new = load(
        &mut stage,
        Filter::Nearest,
        &[&Image::filled(8, 8, BLUE).unwrap()],
    )[0];
    let image = show(&mut stage, &scene);
    assert_eq!([at(&image, 8, 8), at(&image, 24, 8)], [PAPER, INK]);
    assert_eq!([at(&image, 8, 24), at(&image, 24, 24)], [PAPER, INK]);
    // The same recording apart from the picture, which took over the old one's memory.
    scene.clear();
    scene.sprite((8.0, 8.0), Sprite::new(new));
    scene.panel(Rect::new(20.0, 4.0, 8.0, 8.0), 0.0, INK);
    scene.quad(Some(new), square(4.0));
    scene.stroke(&[vec2(20.0, 24.0), vec2(28.0, 24.0)], 8.0, INK);
    assert_eq!(at(&show(&mut stage, &scene), 8, 8), BLUE);
    // Frames later the old one's place is free for another picture, but its name is not.
    let next = load(
        &mut stage,
        Filter::Nearest,
        &[&Image::filled(8, 8, RED).unwrap()],
    )[0];
    scene.clear();
    scene.sprite((8.0, 8.0), Sprite::new(old));
    scene.sprite((24.0, 8.0), Sprite::new(next));
    scene.sprite((8.0, 24.0), Sprite::new(new));
    let image = show(&mut stage, &scene);
    assert_eq!([at(&image, 8, 8), at(&image, 24, 8)], [PAPER, RED]);
    assert_eq!(at(&image, 8, 24), BLUE);
}

#[test]
fn a_window_can_be_photographed_while_it_is_drawn() {
    let mut stage = stage();
    let mut scene = Scene::new();
    scene.shape(
        (32.0, 32.0),
        Shape::polygon(5, 30.0, RED).with_angle(PI / 7.0),
    );
    let mut photo = None;
    stage.frame(0.0, &mut |frame| {
        let camera = frame.screen.camera();
        frame.graphics.window(PAPER).draw(&scene, camera);
        photo = Some(frame.graphics.capture_window().unwrap());
        Flow::Wait
    });
    assert_eq!(photo.unwrap(), stage.picture().unwrap());
}

#[test]
fn palette_swaps_address_original_rgb_before_alpha_and_keep_sprites_independent() {
    let mut stage = stage();
    let near = Color::rgb(254, 0, 0);
    // These share an atlas lookup bucket with red. Only the first is a key.
    let pink = Color::hex(0xff063d);
    let rose = Color::hex(0xff1055);
    let art = [
        RED,
        INK,
        near,
        RED.faded(0.5),
        RED.faded(0.),
        near.faded(0.25),
        pink,
        rose,
    ];
    let image = Image::painted(8, 1, |at| art[at.x as usize]).unwrap();
    let keys = [RED, INK, pink];
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let region = atlas.add_paletted(&image, &keys).unwrap();
    let indexed = atlas.add_indexed(1, 1, &[2], None, &keys).unwrap();
    let ordinary = atlas.add(&image).unwrap();
    let g = stage.graphics();
    let atlas = g.load(atlas).unwrap();
    let sky = g.create_palette(&keys).unwrap();
    g.set_palette_color(sky, RED, INK).unwrap();
    g.set_palette_color(sky, INK, BLUE).unwrap();
    g.set_palette_color(sky, pink, GREEN).unwrap();
    let other = g.clone_palette(sky).unwrap();
    let wrong = g.create_palette(&[INK, RED, pink]).unwrap();
    g.validate_palette(region, sky).unwrap();
    assert!(g.validate_palette(region, wrong).is_err());
    assert!(g.validate_palette(ordinary, sky).is_err());
    let mut scene = Scene::new();
    let sprite = Sprite::new(region).with_anchor(Vec2::ZERO);
    for (row, item) in [
        sprite.with_palette(sky),
        sprite.with_palette(other),
        sprite,
        sprite.with_palette(sky),
        sprite.with_palette(wrong),
    ]
    .into_iter()
    .enumerate()
    {
        scene.group(Group::ordered(row as i32), |s| {
            s.sprite((0., row as f32), item)
        });
    }
    scene.panel(Rect::new(8., 0., 2., 2.), 0., GREEN);
    scene.sprite((10.5, 0.5), Sprite::new(indexed).with_palette(sky));
    let frame = show(&mut stage, &scene);
    assert_eq!(at(&frame, 10, 0), GREEN);
    let row = |frame: &Image, y| [0, 1, 2, 3, 4, 5, 6, 7].map(|x| at(frame, x, y));
    let swapped = [
        INK,
        BLUE,
        near,
        Color::hex(0x7f7f7f),
        PAPER,
        Color::hex(0xffbfbf),
        GREEN,
        rose,
    ];
    assert_eq!(row(&frame, 0), swapped);
    assert_eq!(row(&frame, 1), swapped);
    assert_eq!(at(&frame, 0, 2), RED);
    assert_eq!(at(&frame, 0, 4), PAPER);
    assert_eq!(at(&frame, 8, 0), GREEN);
    stage.graphics().set_palette_color(sky, RED, RED).unwrap();
    let frame = show(&mut stage, &scene);
    assert_eq!([at(&frame, 0, 0), at(&frame, 0, 3)], [RED; 2]);
    assert_eq!(row(&frame, 1), swapped);
    stage.graphics().destroy_palette(sky);
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), PAPER);
    let new = stage.graphics().create_palette(&keys).unwrap();
    assert_ne!(sky, new);
    assert!(stage.graphics().clone_palette(sky).is_err());
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), PAPER);
    stage.graphics().unload(atlas);
    stage.graphics().unload(atlas);
    assert!(stage.graphics().validate_palette(region, other).is_err());
    assert_eq!(at(&show(&mut stage, &scene), 0, 1), PAPER);
}

#[test]
fn indexed_slots_resolve_before_filtering_effects_and_tint() {
    let mut stage = stage();
    let keys = [RED, RED, GREEN];
    let mut atlas = AtlasBuilder::new(Filter::Linear);
    let strip = atlas
        .add_indexed(4, 1, &[2, 0, 1, 2], Some(&[255, 255, 128, 255]), &keys)
        .unwrap();
    let g = stage.graphics();
    g.load(atlas).unwrap();
    let p = g.create_indexed_palette(&keys).unwrap();
    assert!(g.set_palette_color(p, RED, BLUE).is_err());
    assert!(g
        .set_screen_palette(Some(ScreenPalette::Replace(p)))
        .is_err());
    g.set_palette_slot(p, 1, BLUE).unwrap();
    let fx = g
        .load_effect("swap", "vec4 effect(vec2 uv) { return picture(uv).bgra; }")
        .unwrap();
    let mut scene = Scene::new();
    let sprite = Sprite::new(strip.part(1, 0, 2, 1))
        .with_palette(p)
        .with_size((9., 1.))
        .with_anchor(Vec2::ZERO);
    scene.sprite((0., 0.), sprite);
    scene.sprite(
        (0., 1.),
        sprite
            .with_effect(fx, [0.; 4])
            .with_tint(Color::rgb(255, 255, 100)),
    );
    let image = show(&mut stage, &scene);
    assert_eq!(
        [at(&image, 0, 0), at(&image, 8, 0)],
        [RED, Color::hex(0x7f7fff)]
    );
    assert_eq!(at(&image, 0, 1), Color::rgb(0, 0, 100));
    assert_eq!(at(&image, 8, 1), Color::hex(0xff7f7f));
    // Halfway between opaque red and half-alpha blue, over white.
    let mid = at(&image, 4, 0);
    assert!(
        mid.r.abs_diff(191) <= 1 && mid.g.abs_diff(64) <= 1 && mid.b.abs_diff(128) <= 1,
        "{mid:?}"
    );
}

#[test]
fn cycling_a_subrange_refreshes_a_retained_target_only_on_real_changes() {
    let mut stage = stage();
    let keys = [INK, RED, GREEN, BLUE, PAPER];
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let strip = atlas
        .add_indexed(5, 1, &[0, 1, 2, 3, 4], None, &keys)
        .unwrap();
    let g = stage.graphics();
    g.load(atlas).unwrap();
    let p = g.create_palette(&keys).unwrap();
    let target = g.create_target(64, 64, Filter::Nearest).unwrap();
    let mut world = Scene::new();
    world.sprite((2.5, 0.5), Sprite::new(strip).with_palette(p));
    let mut window = Scene::new();
    window.sprite((32., 32.), Sprite::new(target.region()));
    let draw = |stage: &mut Stage| {
        stage.frame(0., &mut |frame| {
            let camera = frame.screen.camera();
            frame.graphics.target(target, INK).draw(&world, camera);
            frame.graphics.window(PAPER).draw(&window, camera);
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        [0, 1, 2, 3, 4].map(|x| at(&image, x, 0))
    };
    assert_eq!(draw(&mut stage), keys);
    stage.graphics().rotate_palette(p, 1..5, 5).unwrap();
    let rotated = [INK, PAPER, RED, GREEN, BLUE];
    assert_eq!(draw(&mut stage), rotated);
    stage.graphics().rotate_palette(p, 1..5, -8).unwrap();
    stage.graphics().set_palette_color(p, RED, PAPER).unwrap();
    assert_eq!(draw(&mut stage), rotated);
    assert!(!stage.painted());
    stage.graphics().rotate_palette(p, 1..5, -1).unwrap();
    assert_eq!(draw(&mut stage), keys);
    assert!(stage.painted());
}

#[test]
fn screen_palette_maps_the_finished_window_including_clears_overlays_and_captures() {
    let mut stage = stage();
    let mut scene = Scene::new();
    scene.panel(Rect::new(1., 1., 5., 3.), 0., RED);
    scene.panel(Rect::new(3., 1., 2., 3.), 0., PAPER.faded(0.5));
    let g = stage.graphics();
    let p = g.create_palette(&[RED, PAPER, INK]).unwrap();
    g.set_palette_color(p, RED, INK).unwrap();
    g.set_palette_color(p, INK, BLUE).unwrap();
    g.set_palette_color(p, PAPER, GREEN).unwrap();
    g.set_screen_palette(None).unwrap();
    g.set_screen_palette(Some(ScreenPalette::Nearest(p)))
        .unwrap();
    g.set_screen_palette(None).unwrap();
    g.set_screen_palette(Some(ScreenPalette::Replace(p)))
        .unwrap();
    let mut photo = None;
    stage.frame(0., &mut |frame| {
        frame
            .graphics
            .window(PAPER)
            .draw(&scene, frame.screen.camera());
        photo = Some(frame.graphics.capture_window().unwrap());
        Flow::Wait
    });
    let first = stage.picture().unwrap();
    assert_eq!(photo.unwrap(), first);
    assert_eq!(
        [at(&first, 0, 0), at(&first, 1, 1), at(&first, 3, 1)],
        [GREEN, INK, Color::hex(0xff8080)]
    );
    assert_eq!(show(&mut stage, &scene), first);
    assert!(!stage.painted());
    stage.graphics().set_palette_color(p, RED, BLUE).unwrap();
    assert_eq!(at(&show(&mut stage, &scene), 1, 1), BLUE);
    assert!(stage.painted());
    stage.screen().size = vec2(13., 7.);
    stage.screen().scale = 2.;
    let resized = show(&mut stage, &scene);
    assert_eq!([at(&resized, 2, 2), at(&resized, 25, 13)], [BLUE, GREEN]);
    stage.graphics().set_screen_palette(None).unwrap();
    assert_eq!(at(&show(&mut stage, &scene), 2, 2), RED);
    show(&mut stage, &scene);
    assert!(!stage.painted());
}

#[test]
fn nearest_uses_the_displayed_colors_and_first_slot_on_ties() {
    let mut stage = stage();
    let mut scene = Scene::new();
    scene.panel(Rect::new(0., 0., 4., 1.), 0., Color::hex(0x808080));
    // At the low corner of a cell, the first slot ties a closer-to-center neighbor.
    for size in [2, 64] {
        let g = stage.graphics();
        let mut keys = vec![INK; size];
        keys[..2].copy_from_slice(&[RED, BLUE]);
        let p = g.create_indexed_palette(&keys).unwrap();
        g.set_palette_color(p, RED, Color::hex(0x7f8080)).unwrap();
        g.set_palette_color(p, BLUE, Color::hex(0x818080)).unwrap();
        g.set_screen_palette(Some(ScreenPalette::Nearest(p)))
            .unwrap();
        let frame = show(&mut stage, &scene);
        assert_eq!(
            [at(&frame, 0, 0), at(&frame, 0, 1)],
            [Color::hex(0x7f8080), Color::hex(0x818080)]
        );
        stage.graphics().rotate_palette(p, 0..2, 1).unwrap();
        assert_eq!(at(&show(&mut stage, &scene), 0, 0), Color::hex(0x818080));
        stage.graphics().destroy_palette(p);
        assert_eq!(at(&show(&mut stage, &scene), 0, 0), Color::hex(0x808080));
    }
}

#[test]
fn oklab_matches_straight_colors_and_preserves_coverage_across_mode_changes() {
    let mut stage = stage();
    let p = stage.graphics().create_palette(&[INK, PAPER]).unwrap();
    let mut scene = Scene::new();
    scene.panel(Rect::new(0., 0., 1., 1.), 0., GREEN);
    scene.panel(Rect::new(1., 0., 1., 1.), 0., BLUE);
    scene.panel(Rect::new(2., 0., 1., 1.), 0., RED.faded(0.25));
    let draw = |stage: &mut Stage, mode| {
        stage.graphics().set_screen_palette(Some(mode)).unwrap();
        stage.frame(0., &mut |f| {
            f.graphics
                .window(Color::TRANSPARENT)
                .draw(&scene, f.screen.camera());
            Flow::Wait
        });
        let image = stage.picture().unwrap();
        [0, 1, 2, 3].map(|x| at(&image, x, 0))
    };
    // Pure green and red are nearer black in byte RGB. Both have OKLab L > 0.5.
    assert_eq!(
        draw(&mut stage, ScreenPalette::Nearest(p)),
        [INK, INK, INK.faded(0.25), Color::TRANSPARENT]
    );
    assert_eq!(
        draw(&mut stage, ScreenPalette::NearestOklab(p)),
        [PAPER, INK, PAPER.faded(0.25), Color::TRANSPARENT]
    );
    stage.graphics().set_palette_slot(p, 1, GREEN).unwrap();
    assert_eq!(draw(&mut stage, ScreenPalette::NearestOklab(p))[0], GREEN);
    assert_eq!(draw(&mut stage, ScreenPalette::Nearest(p))[0], GREEN);
}

#[test]
fn nearest_keeps_late_winners_in_dense_colors_across_edits() {
    let mut stage = stage();
    let mut colors = [INK; 256];
    colors[255] = Color::hex(0x1f1f1f);
    let p = stage.graphics().create_indexed_palette(&colors).unwrap();
    stage
        .graphics()
        .set_screen_palette(Some(ScreenPalette::Nearest(p)))
        .unwrap();
    let mut scene = Scene::new();
    scene.panel(Rect::new(0., 0., 1., 1.), 0., Color::hex(0x1e1e1e));
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), colors[255]);
    // Both handles have the same revision, but different winners in the same cell.
    let g = stage.graphics();
    let other = g.create_indexed_palette(&[PAPER; 16]).unwrap();
    g.set_screen_palette(Some(ScreenPalette::Nearest(other)))
        .unwrap();
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), PAPER);
    stage
        .graphics()
        .set_screen_palette(Some(ScreenPalette::Nearest(p)))
        .unwrap();
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), colors[255]);
    stage.graphics().set_palette_slot(p, 255, PAPER).unwrap();
    let edited = show(&mut stage, &scene);
    assert_eq!([at(&edited, 0, 0), at(&edited, 1, 0)], [INK, PAPER]);
    assert_eq!(show(&mut stage, &scene), edited);
    assert!(!stage.painted());

    // Both black and blue 1 fall inside the same closed OKLab cell, so all 256
    // slots must compete. Truncating the list would lose the only blue pixel.
    let dim_blue = Color::rgb(0, 0, 1);
    let g = stage.graphics();
    g.set_palette_slot(p, 255, dim_blue).unwrap();
    g.set_screen_palette(Some(ScreenPalette::NearestOklab(p)))
        .unwrap();
    scene.clear();
    scene.panel(Rect::new(0., 0., 1., 1.), 0., dim_blue);
    assert_eq!(at(&show(&mut stage, &scene), 0, 0), dim_blue);
}

#[test]
fn every_palette_size_can_address_its_last_slot() {
    let mut stage = stage();
    for n in [1, 8, 16, 24, 32, 64, 256] {
        let keys: Vec<_> = (0..n).map(|i| Color::rgb((i * 73) as u8, 0, 50)).collect();
        let last = keys[n - 1];
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        let region = atlas
            .add_paletted(&Image::filled(1, 1, last).unwrap(), &keys)
            .unwrap();
        let g = stage.graphics();
        let loaded = g.load(atlas).unwrap();
        let p = g.create_palette(&keys).unwrap();
        g.set_palette_color(p, last, GREEN).unwrap();
        let mut scene = Scene::new();
        scene.sprite((0.5, 0.5), Sprite::new(region).with_palette(p));
        scene.sprite((1.5, 0.5), Sprite::new(region));
        scene.panel(Rect::new(2., 0., 1., 1.), 0., Color::rgb(0, 254, 1));
        g.set_screen_palette(Some(ScreenPalette::Replace(p)))
            .unwrap();
        let image = show(&mut stage, &scene);
        assert_eq!(
            [at(&image, 0, 0), at(&image, 1, 0), at(&image, 2, 0)],
            [GREEN, GREEN, Color::rgb(0, 254, 1)],
            "{n}"
        );
        stage
            .graphics()
            .set_screen_palette(Some(ScreenPalette::Nearest(p)))
            .unwrap();
        assert_eq!(at(&show(&mut stage, &scene), 2, 0), GREEN);
        stage.graphics().destroy_palette(p);
        stage.graphics().unload(loaded);
    }
}

#[test]
fn invalid_palette_edits_and_imports_leave_the_resources_usable() {
    let mut stage = Stage::blind(2., 2.);
    let g = stage.graphics();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let art = Image::filled(1, 1, RED).unwrap();
    for invalid in [&[][..], &[RED, RED], &[Color::TRANSPARENT], &[RED; 257]] {
        assert!(g.create_palette(invalid).is_err());
        assert!(atlas.add_paletted(&art, invalid).is_err());
    }
    assert!(atlas.add_indexed(1, 1, &[1], None, &[RED]).is_err());
    assert!(atlas.add_indexed(1, 1, &[0], Some(&[]), &[RED]).is_err());
    let region = atlas.add_paletted(&art, &[RED]).unwrap();
    g.load(atlas).unwrap();
    let p = g.create_palette(&[RED]).unwrap();
    assert!(g.set_palette_color(p, BLUE, GREEN).is_err());
    assert!(g.set_palette_color(p, RED, Color::TRANSPARENT).is_err());
    assert!(g.rotate_palette(p, 0..0, 1).is_err());
    assert!(g.rotate_palette(p, 0..2, 1).is_err());
    assert!(g.set_palette_slot(p, usize::MAX, GREEN).is_err());
    g.validate_palette(region, p).unwrap();
    g.set_palette_color(p, RED, BLUE).unwrap();
}

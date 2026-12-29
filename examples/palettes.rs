//! Compare the original with one change at a time: sunset and a new paint job for
//! the right glider, cycling water colors, then a wave across the entire view.
//! Three screen palettes follow. The last two cameras combine shaders and palettes.

use oxirea::prelude::*;
use std::time::Duration;

const WORLD: Rect = Rect::new(0., 0., 240., 120.);
const RED: Color = Color::rgb(255, 0, 0);
const SKY: [u32; 4] = [0x365083, 0x577cb0, 0x90b3cc, 0xffc897];
const SUNSET: [u32; 4] = [0x792447, 0xc74150, 0xf16a52, 0xffab68];
const WATER: [u32; 4] = [0x326888, 0x407c95, 0x5398ab, 0x82c5c2];

fn main() -> Result<(), RunError> {
    run(Config::new("Palette flight", 960, 480), flight)
}

fn flight(g: &mut Graphics) -> Result<impl FnMut(&mut Frame<'_>) -> Flow, StartError> {
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let keys = SKY
        .into_iter()
        .chain(WATER)
        .map(Color::hex)
        .collect::<Vec<_>>();
    let coast = atlas.add_paletted(&Image::painted(240, 120, landscape)?, &keys)?;
    let weather = g.create_palette(&keys)?;
    let glider = atlas.add_paletted(&glider()?, &[RED])?;
    let left = g.create_palette(&[RED])?;
    let right = g.clone_palette(left)?;
    g.load(atlas)?;

    // Record once. The cameras and color tables change during the animation.
    let mut scene = Scene::new();
    scene.sprite(WORLD.center(), Sprite::new(coast).with_palette(weather));
    let ship = Sprite::new(glider).with_size((54., 24.));
    scene.sprite((55., 42.), ship.with_palette(left));
    scene.sprite((178., 34.), ship.with_palette(right));

    let signal = g.create_palette(&[RED])?;
    g.set_palette_color(signal, RED, Color::hex(0x34ffe3))?;
    // SLSO8 by Luis Miguel Maldonado: https://lospec.com/palette-list/slso8
    let eight = g.create_palette(
        &[
            0x0d2b45, 0x203c56, 0x544e68, 0x8d697a, 0xd08159, 0xffaa5e, 0xffd4a3, 0xffecd6,
        ]
        .map(Color::hex),
    )?;
    let night = g.create_palette(
        &[
            0x080f2e, 0x18214c, 0x2a396b, 0x294c85, 0x395da2, 0x398bbc, 0x55a8ca, 0x86dbdf,
            0xa6f0e4, 0xd2ffec, 0xf4fff5,
        ]
        .map(Color::hex),
    )?;
    let dusk = g.create_palette(
        &[
            0x20112d, 0x441738, 0x70234a, 0x8b3251, 0xa33a4e, 0xd04b52, 0xea7357, 0xff9654,
            0xffbe71, 0xffdf88, 0xfff3c3,
        ]
        .map(Color::hex),
    )?;
    let wave = g.load_effect(
        "wave",
        "vec4 effect(vec2 uv) {
        float row = floor(uv.y * 120.0);
        uv.x += sin(row * 0.2 + params.x) * 0.012;
        return picture(uv);
    }",
    )?;
    let moonlight = g.load_effect(
        "moonlight",
        "vec4 effect(vec2 uv) {
        vec4 p = picture(uv);
        float l = dot(p.rgb, vec3(0.25, 0.55, 0.20));
        float glow = l * (1.0 - l);
        return vec4(l - glow, l, l + glow, p.a);
    }",
    )?;
    let heat = g.load_effect(
        "heat",
        "vec4 effect(vec2 uv) {
        float wave = sin(floor(uv.y * 120.0) * 0.8 + params.x);
        uv.x += wave * 0.016 * smoothstep(0.45, 0.8, uv.y);
        vec4 p = picture(uv);
        float l = dot(p.rgb, vec3(0.25, 0.55, 0.20));
        return vec4(l * (2.0 - l), l * l, l * 0.58, p.a);
    }",
    )?;
    let mut hud = Scene::new();
    hud.panel(Rect::new(119., 0., 2., 120.), 0., Color::hex(0x090a12));
    for x in [5., 125.] {
        for i in 0..3 {
            hud.panel(Rect::new(x + i as f32 * 6., 5., 5., 2.), 0., Color::WHITE);
        }
    }
    let mut last_water = 0;
    Ok(move |frame: &mut Frame<'_>| {
        let seconds = frame.time.elapsed % 18.;
        let phase = (seconds / 2.) as i32;
        let g = &mut frame.graphics;
        // Slots 0..4 belong to the sky. Restore 4..8 even if a frame skips the wrap.
        let water = if phase == 2 {
            (seconds * 8.) as i32 % 4
        } else {
            0
        };
        if water != last_water {
            g.rotate_palette(weather, 4..8, water - last_water).unwrap();
            last_water = water;
        }
        let sky = if phase == 1 { SUNSET } else { SKY };
        for (original, color) in SKY.into_iter().zip(sky) {
            g.set_palette_color(weather, Color::hex(original), Color::hex(color))
                .unwrap();
        }
        g.set_palette_color(right, RED, if phase == 1 { Color::BLACK } else { RED })
            .unwrap();
        g.set_screen_palette(match phase {
            4 => Some(ScreenPalette::Replace(signal)),
            5 => Some(ScreenPalette::Nearest(eight)),
            6 => Some(ScreenPalette::NearestOklab(eight)),
            _ => None,
        })
        .unwrap();
        let full = Camera::fit(WORLD, frame.screen.bounds());
        let mut window = g.window(Color::BLACK);
        if phase == 3 {
            let angle = (frame.time.elapsed.fract() as f32) * std::f32::consts::TAU;
            window.draw(&scene, full.with_effect(wave, [angle, 0., 0., 0.]));
        } else if phase >= 7 {
            let view = |world_x, x| {
                Camera::new(
                    Rect::new(world_x, 0., 120., 120.),
                    Rect::from_origin_size(full.to_canvas((x, 0.)), Vec2::splat(full.viewport.h)),
                )
            };
            let cold = view(16., 0.)
                .with_effect(moonlight, [0.; 4])
                .with_palette(ScreenPalette::NearestOklab(night));
            let warm = view(104., 120.)
                .with_effect(heat, [frame.time.elapsed as f32 * 5., 0., 0., 0.])
                .with_palette(ScreenPalette::NearestOklab(dusk));
            window.draw(&scene, cold);
            window.draw(&scene, warm);
            window.draw(&hud, full);
        } else {
            window.draw(&scene, full);
        }
        // Sleep through stills. An input event may wake us early, so aim for the
        // next boundary on the same clock instead of restarting the interval.
        let interval = match phase {
            2 | 3 | 7 | 8 => 0.125,
            _ => 2.,
        };
        Flow::WaitFor(Duration::from_secs_f64(interval - seconds % interval))
    })
}

fn glider() -> Result<Image, oxirea::ImageError> {
    let rows = [
        "............###............",
        "...........#www#...........",
        "..........#wrcrw#..........",
        "..#......#wrcccrw#......#..",
        ".#r#...##wrccbccrw##...#r#.",
        ".#rw###wwrrbbbbrrww###wrw#.",
        "#wrrwwwwbbwwwwwwwbbwwwwrrw#",
        "#wwwwbbrrwwyyyyywwrrbbwwww#",
        "###bbrrrbbbbbbbbbbbrrrbb###",
        "...#####byy#####yyb#####...",
        "........#yy#...#yy#........",
        ".........##.....##.........",
    ];
    Image::painted(27, 12, |at| {
        match rows[at.y as usize].as_bytes()[at.x as usize] {
            b'#' => Color::hex(0x1b2039),
            b'w' => Color::hex(0xfff1cd),
            b'r' => RED,
            b'c' => Color::hex(0x66dade),
            b'b' => Color::hex(0x454267),
            b'y' => Color::hex(0xffad42),
            _ => Color::TRANSPARENT,
        }
    })
}

fn landscape(at: Vec2) -> Color {
    let (x, y) = (at.x as i32, at.y as i32);
    let sun = (x - 120).abs();
    let ridge = |s: f32| (s.sin() * 6. + (s * 2.8).sin() * 3. + (s * 6.3).cos() * 1.5) as i32;
    let rgb = if y >= 84 {
        let wave = (x + y * y * 7) / (2 + y / 21);
        if sun < (y - 78) / 2 && (wave + y) % 4 < 2 {
            0xffd196
        } else if (wave * 7 + y * 3) % 11 < 4 {
            WATER[((wave + y) % 4) as usize]
        } else if y < 92 {
            0x548fa1
        } else {
            0x234c70
        }
    } else if y >= 86 - sun / 6 + ridge(at.x / 15.) {
        0x202d50
    } else if y >= 74 - sun / 9 + ridge(at.x / 10.) {
        0x544f79
    } else if y >= 66 - sun / 12 + ridge(at.x / 14.) {
        0x9d7390
    } else if sun * sun + (y - 48).pow(2) < 22 * 22 && (y < 48 || y % 4 != 0) {
        0xffefae
    } else if (x * 1531 + y * 181 + x * y * 3) % 379 == 3 && y < 30 {
        0xfff2ec
    } else {
        SKY[((y + (x + y) % 2 * 2) / 17).min(3) as usize]
    };
    Color::hex(rgb)
}

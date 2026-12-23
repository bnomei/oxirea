//! A pond of fish painted at startup, water made by a shader, and food wherever you tap.
//!
//! The ground is drawn once into a target. The water effect bends that picture, and the fish
//! share one draw call however many there are.

use oxirea::prelude::*;

const POND: Rect = Rect::new(0.0, 0.0, 640.0, 400.0);
const FISH: u16 = 300;
/// Swim strokes painted for every kind of fish.
const STROKES: u16 = 8;

struct Fish {
    at: Vec2,
    way: f32,
    stroke: f32,
    kind: u16,
}

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Pond", 960, 600), |graphics| {
        let mut atlas = AtlasBuilder::new(Filter::Linear);
        let kinds = [0xF2843Bu32, 0xF5F0E6, 0xE0463C].map(Color::hex);
        let sheet = Image::painted(48 * u32::from(STROKES), 24 * 3, |at| {
            let cell = (at / vec2(48.0, 24.0)).floor();
            fish(
                at - cell * vec2(48.0, 24.0),
                cell.x / f32::from(STROKES),
                kinds[cell.y as usize],
            )
        })?;
        let sheet = atlas.add(&sheet)?;
        graphics.load(atlas)?;
        let water = graphics.load_effect("water", include_str!("water.glsl"))?;
        let ground = graphics.create_target(1280, 800, Filter::Linear)?;

        let (mut bed, mut scene) = (Scene::new(), Scene::new());
        draw_bed(&mut bed);
        let mut shoal: Vec<Fish> = (0..FISH).map(spawn).collect();
        let mut food: Vec<(Vec2, f32)> = Vec::new();
        Ok(move |frame: &mut Frame<'_>| {
            let camera = Camera::fit(POND, frame.screen.bounds());
            for pointer in frame.input.pointers() {
                if pointer.phase == PointerPhase::Down {
                    food.push((camera.to_world(pointer.position), 0.0));
                }
            }
            food.retain_mut(|(_, age)| {
                *age += frame.time.delta;
                *age < 5.0
            });
            for fish in &mut shoal {
                swim(fish, &food, frame.time.delta);
            }

            let all = Rect::new(0.0, 0.0, 1280.0, 800.0);
            // Recorded every frame, painted only once: it never changes.
            let mut target = frame.graphics.target(ground, Color::hex(0x2C6E6B));
            target.draw(&bed, Camera::new(POND, all));

            scene.clear();
            let seconds = frame.time.elapsed as f32;
            let surface = Sprite::new(ground.region())
                .with_size(POND.size())
                .with_effect(water, [seconds, 6.0, 0.0, 0.0]);
            scene.sprite(POND.center(), surface);
            for fish in &shoal {
                let stroke = fish.stroke as u16 % STROKES;
                let sprite = Sprite::new(sheet.cell(48, 24, fish.kind * STROKES + stroke))
                    .with_size((24.0, 12.0))
                    .with_angle(fish.way);
                let shade = sprite.with_tint(Color::rgba(0, 0, 0, 50));
                scene.sprite(fish.at + vec2(3.0, 6.0), shade);
                scene.sprite(fish.at, sprite);
            }
            for &(at, age) in &food {
                let ripple = Color::WHITE.faded(0.6 - age);
                scene.shape(at, Shape::ring(6.0 + 60.0 * age, 1.5, ripple));
                scene.shape(at, Shape::circle(2.5, Color::hex(0x7A4A21)));
            }
            frame
                .graphics
                .window(Color::hex(0x10201F))
                .draw(&scene, camera);
            Flow::Continue
        })
    })
}

/// One pixel of a fish that swims to the right. `phase` runs through one stroke of its tail.
fn fish(at: Vec2, phase: f32, color: Color) -> Color {
    let sway = |x: f32| ((phase - x / 48.0) * std::f32::consts::TAU).sin() * (40.0 - x) * 0.09;
    let p = vec2(at.x, at.y - 12.0 - sway(at.x));
    let body = 1.0 - ((p.x - 28.0) / 16.0).powi(2) - (p.y / 6.0).powi(2);
    let tail = (p.x - 3.0)
        .min(16.0 - p.x)
        .min((17.0 - p.x) * 0.55 - p.y.abs());
    let cover = (body * 4.0).max(tail).clamp(0.0, 1.0);
    if vec2(p.x - 38.0, p.y.abs() - 2.5).length() < 1.3 {
        return Color::BLACK;
    }
    let shade = 0.25 * (p.y.abs() / 6.0) + 0.15 * (p.x * 0.7).sin().max(0.0);
    color.mix(Color::BLACK, shade).faded(cover)
}

fn draw_bed(bed: &mut Scene) {
    for stone in 0..90u16 {
        let at = vec2(scatter(stone, 3), scatter(stone, 5)) * POND.size();
        let size = vec2(14.0, 9.0) * (0.6 + 1.6 * scatter(stone, 7));
        let color = Color::hex(0x24544F).mix(Color::hex(0x5B8A7A), scatter(stone, 11));
        let stone = Shape::ellipse(size, color).with_angle(scatter(stone, 13) * 3.0);
        bed.shape(at, stone);
    }
}

fn spawn(number: u16) -> Fish {
    Fish {
        at: vec2(scatter(number, 17), scatter(number, 19)) * POND.size(),
        way: scatter(number, 23) * std::f32::consts::TAU,
        stroke: scatter(number, 29) * 8.0,
        kind: number % 3,
    }
}

/// Swims towards the nearest food, and otherwise ahead, turning back at the shore.
fn swim(fish: &mut Fish, food: &[(Vec2, f32)], delta: f32) {
    let away = |(at, _): &&(Vec2, f32)| at.distance_squared(fish.at);
    let nearest = food.iter().min_by(|a, b| away(a).total_cmp(&away(b)));
    let shore = !POND.inset(20.0).contains(fish.at);
    let (goal, speed) = match nearest {
        Some((at, _)) if at.distance(fish.at) < 220.0 => (*at, 70.0),
        _ if shore => (POND.center(), 30.0),
        _ => (fish.at + Vec2::from_angle(fish.way), 25.0),
    };
    let turn = Vec2::from_angle(fish.way).angle_to(goal - fish.at);
    let wander = (fish.stroke * 0.15 + f32::from(fish.kind)).sin() * 0.6;
    fish.way += (turn.clamp(-1.0, 1.0) * 3.0 + wander) * delta;
    fish.at += Vec2::from_angle(fish.way) * speed * delta;
    fish.stroke += speed * 0.3 * delta;
}

/// A number from zero to one that is always the same for the same input.
fn scatter(number: u16, salt: u32) -> f32 {
    let mixed = (u32::from(number) + 1).wrapping_mul(0x9E37_79B1 ^ salt.wrapping_mul(0x85EB_CA6B));
    (mixed ^ mixed >> 15).wrapping_mul(0x2C1B_3C6D) as f32 / u32::MAX as f32
}

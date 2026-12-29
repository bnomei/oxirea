//! Compare shader-drawn shapes with a triangle, a stroke and a colored quad.

use oxirea::prelude::*;

const INK: Color = Color::hex(0xE8ECF4);
const BLUE: Color = Color::hex(0x4C8DFF);
const GOLD: Color = Color::hex(0xF2B84B);
const ROSE: Color = Color::hex(0xE8607A);
const MINT: Color = Color::hex(0x4FC9A4);

/// The page is laid out for this size and scaled to the window.
const PAGE: Rect = Rect::new(0.0, 0.0, 720.0, 560.0);

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Shapes", 720, 560), |_graphics| {
        let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf"))?;
        let mut scene = Scene::new();
        Ok(move |frame: &mut Frame<'_>| {
            scene.clear();
            draw(&mut scene, &font, frame.time.elapsed as f32);
            let camera = Camera::fit(PAGE, frame.screen.safe_area);
            let mut window = frame.graphics.window(Color::hex(0x161B26));
            window.draw(&scene, camera);
            Flow::Continue
        })
    })
}

fn draw(scene: &mut Scene, font: &Font, now: f32) {
    // All the shapes return to their starting pose as the arc completes a turn.
    let turn = (now * 0.25).fract();
    let angle = turn * std::f32::consts::TAU;
    let shapes = [
        ("rect", Shape::rect((80.0, 56.0), BLUE)),
        ("rounded", Shape::rect((80.0, 56.0), BLUE).with_corner(14.0)),
        ("circle", Shape::circle(34.0, GOLD)),
        ("ellipse", Shape::ellipse((88.0, 52.0), GOLD)),
        ("ring", Shape::ring(34.0, 8.0, MINT)),
        ("arc", Shape::arc(34.0, 8.0, 0.0..turn, MINT)),
        ("triangle", Shape::polygon(3, 38.0, ROSE)),
        ("hexagon", Shape::polygon(6, 36.0, ROSE)),
        (
            "border",
            Shape::rect((80.0, 56.0), BLUE).with_border(4.0, INK),
        ),
        (
            "turned",
            Shape::rect((64.0, 44.0), BLUE).with_angle(angle * 0.5),
        ),
        (
            "outline",
            Shape::circle(34.0, Color::TRANSPARENT).with_border(3.0, GOLD),
        ),
        (
            "fading",
            Shape::circle(34.0, GOLD.faded(0.5 + 0.5 * angle.sin())),
        ),
        (
            "diamond",
            Shape::polygon(4, 36.0, MINT).with_border(4.0, INK),
        ),
        (
            "octagon",
            Shape::polygon(8, 36.0, MINT).with_angle(angle * 0.25),
        ),
    ];
    for (place, (name, shape)) in shapes.into_iter().enumerate() {
        let (column, row) = (place % 5, place / 5);
        let at = vec2(84.0 + 138.0 * column as f32, 64.0 + 126.0 * row as f32);
        scene.shape(at, shape);
        label(scene, font, name, at);
    }

    let at = vec2(84.0 + 138.0 * 4.0, 64.0 + 126.0 * 2.0);
    let corners = [vec2(-36.0, 28.0), vec2(4.0, -32.0), vec2(38.0, 20.0)];
    scene.triangle(corners.map(|corner| at + corner), ROSE);
    label(scene, font, "any triangle", at);

    let from = vec2(40.0, 470.0);
    scene.line(from, from + vec2(100.0, 40.0), 1.0, INK);
    scene.line(from + vec2(0.0, 20.0), from + vec2(100.0, 60.0), 5.0, INK);
    label(scene, font, "lines", from + vec2(50.0, 10.0));

    let wave: [Vec2; 60] = std::array::from_fn(|step| {
        let along = step as f32 / 59.0;
        let swing = (along * 14.0 + angle * 2.0).sin() * 24.0 * (1.0 - along * 0.6);
        vec2(190.0 + along * 270.0, 490.0 + swing)
    });
    scene.stroke(&wave, 6.0, MINT);
    label(scene, font, "stroke", vec2(325.0, 480.0));

    let corners = [
        (500.0, 458.0, BLUE),
        (680.0, 458.0, ROSE),
        (680.0, 520.0, GOLD),
        (500.0, 520.0, MINT),
    ];
    scene.quad(
        None,
        corners.map(|(x, y, color)| Corner {
            at: vec2(x, y),
            texel: Vec2::ZERO,
            color,
        }),
    );
    label(scene, font, "blended quad", vec2(590.0, 480.0));
}

fn label(scene: &mut Scene, font: &Font, text: &str, at: Vec2) {
    let width = font.measure(text, 14.0).width;
    let start = at + vec2(-width / 2.0, 64.0);
    scene.text(font, text, start, 14.0, INK.faded(0.7));
}

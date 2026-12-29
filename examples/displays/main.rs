//! Run `cargo run --example displays`. Click, tap or press Space to cycle through
//! plain pixels, a CRT, a four-shade LCD and offset print. The hearts stay sharp.

use oxirea::{monotron, prelude::*};
use std::f32::consts::TAU;
use std::time::Duration;

const WORLD: Rect = Rect::new(0., 0., 192., 112.);

fn main() -> Result<(), RunError> {
    run(
        Config::new("Harbour · Tap to change display", 1152, 672),
        harbour,
    )
}

fn harbour(g: &mut Graphics) -> Result<impl FnMut(&mut Frame<'_>) -> Flow, StartError> {
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let sheet = atlas.add(&Image::from_png(include_bytes!("harbour.png"))?)?;
    g.load(atlas)?;
    let modes = [
        None,
        Some(g.load_effect("crt", monotron::CRT)?),
        Some(g.load_effect("lcd", monotron::LCD)?),
        Some(g.load_effect("print", monotron::PRINT)?),
    ];
    let mut mode = 0;

    // The bottom strip holds the pier tiles, props, moving sprites and HUD.
    let strip = sheet.part(0, 112, 192, 16);
    let tile = move |x, w| Sprite::new(strip.part(x, 0, w, 16)).with_anchor(Vec2::ZERO);
    let mut coast = Scene::new();
    coast.sprite(WORLD.center(), Sprite::new(sheet.part(0, 0, 192, 112)));
    let mut pier = Scene::new();
    for i in 0..24 {
        let x = f32::from(i * 8);
        if i % 3 == 1 {
            pier.sprite((x, 96.), tile(24, 8));
        }
        let plank = strip.cell(8, 8, i % 3);
        pier.sprite((x + 4., 92.), Sprite::new(plank));
    }
    for x in [8., 32., 112., 136., 160.] {
        pier.sprite((x, 72.), tile(32, 32));
    }
    pier.sprite((24., 72.), tile(128, 16));
    pier.sprite((38., 72.), tile(128, 16));
    pier.sprite((31., 58.), tile(128, 16));
    pier.sprite((130., 72.), tile(112, 16));
    pier.sprite((80., 72.), tile(64, 16));

    let mut hud = Scene::new();
    for x in [11., 21., 31.] {
        hud.sprite((x, 10.), Sprite::new(strip.part(104, 0, 8, 8)));
    }
    let mut moving = Scene::new();
    Ok(move |frame: &mut Frame<'_>| {
        if frame.input.pressed(Key::Space)
            || frame
                .input
                .pointers()
                .any(|p| p.phase == PointerPhase::Down)
        {
            mode = (mode + 1) % modes.len();
        }

        // The gull crosses the view in one round trip of the boat.
        let t = (frame.time.elapsed % 16.) as f32;
        moving.clear();
        let boat = (
            67. + (23. * (t * TAU / 16.).cos()).round(),
            56. + (t * TAU / 2.).sin().round(),
        );
        moving.sprite(boat, tile(80, 24));
        let gull = (
            (t * 13. + 68.).floor() % 208. - 16.,
            23. + (t * TAU / 4.).sin().round(),
        );
        let wings = if t % 0.5 < 0.25 { 144 } else { 160 };
        moving.sprite(gull, tile(wings, 16));

        // A single mask spans every tile, even where two scenes overlap.
        let plain = Camera::fit(WORLD, frame.screen.bounds());
        let view = match modes[mode] {
            Some(effect) => plain.with_effect(effect, [WORLD.w, WORLD.h, 0., 0.]),
            None => plain,
        };
        let mut window = frame.graphics.window(Color::BLACK);
        window.draw(&coast, view);
        window.draw(&moving, view);
        window.draw(&pier, view);
        window.draw(&hud, plain);
        Flow::WaitFor(Duration::from_millis(83))
    })
}

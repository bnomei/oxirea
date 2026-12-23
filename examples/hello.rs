//! The smallest window: a button that counts, and a game that rests until it is touched.

use oxirea::prelude::*;

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Hello", 400, 300), |_graphics| {
        let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf"))?;
        let (mut scene, mut touch) = (Scene::default(), Touch::default());
        let mut taps = 0;
        Ok(move |frame: &mut Frame<'_>| {
            touch.update(frame.input, frame.time);
            if touch.tapped("button") {
                taps += 1;
            }
            touch.consume();

            let button = Rect::centered(frame.screen.bounds().center(), (200.0, 64.0));
            let color = Color::hex(0x3D6FD9).mix(Color::WHITE, touch.feel("button").press * 0.3);
            let label = format!("Tapped {taps}");
            let width = font.measure(&label, 24.0).width;
            scene.clear();
            scene.panel(button, 16.0, color);
            let start = button.center() + vec2(-width / 2.0, 8.0);
            scene.text(&font, &label, start, 24.0, Color::WHITE);
            scene.zone("button", button);

            let camera = frame.screen.camera();
            let mut window = frame.graphics.window(Color::hex(0x161B26));
            touch.draw(&mut window, &scene, camera);
            Flow::Wait
        })
    })
}

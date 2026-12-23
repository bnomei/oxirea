//! A settings page: sliders that follow the finger, a switch, and a button that wants to be held.

use oxirea::prelude::*;

const PAGE: Rect = Rect::new(0.0, 0.0, 390.0, 420.0);
const INK: Color = Color::hex(0xE8ECF4);
const TRACK: Color = Color::hex(0x323A4B);
const GOLD: Color = Color::hex(0xF2B84B);

#[derive(Copy, Clone, Debug, PartialEq)]
enum Zone {
    Music,
    Effects,
    Haptics,
    Reset,
}

struct Settings {
    music: f32,
    effects: f32,
    haptics: bool,
}

impl Settings {
    const ORIGINAL: Self = Self {
        music: 0.8,
        effects: 0.6,
        haptics: true,
    };
}

fn main() -> Result<(), RunError> {
    oxirea::run(Config::new("Settings", 390, 420), |_graphics| {
        let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf"))?;
        let (mut scene, mut touch) = (Scene::default(), Touch::default());
        let mut settings = Settings::ORIGINAL;
        // How far the switch has moved. It glides, so it lags behind the setting.
        let mut knob = 1.0;
        Ok(move |frame: &mut Frame<'_>| {
            let camera = Camera::fit(PAGE, frame.screen.safe_area);
            touch.update(frame.input, frame.time);
            for gesture in touch.gestures() {
                react(&mut settings, gesture, camera);
            }
            touch.consume();
            let goal = f32::from(settings.haptics);
            let step = frame.time.delta * 8.0;
            knob += (goal - knob).clamp(-step, step);

            scene.clear();
            draw(&mut scene, &font, &settings, &touch, knob);
            let mut window = frame.graphics.window(Color::hex(0x161B26));
            touch.draw(&mut window, &scene, camera);
            if knob != goal || touch.moving() {
                Flow::Continue
            } else {
                Flow::Wait
            }
        })
    })
}

fn track(row: f32) -> Rect {
    Rect::new(130.0, 40.0 + 70.0 * row, 230.0, 44.0)
}

fn react(settings: &mut Settings, gesture: &Gesture<Zone>, camera: Camera) {
    let along = |row: f32| {
        let at = camera.to_world(gesture.at);
        ((at.x - track(row).x) / track(row).w).clamp(0.0, 1.0)
    };
    match (gesture.zone, gesture.kind) {
        (Zone::Music, GestureKind::Press | GestureKind::Drag(_)) => settings.music = along(0.0),
        (Zone::Effects, GestureKind::Press | GestureKind::Drag(_)) => settings.effects = along(1.0),
        (Zone::Haptics, GestureKind::Tap) => settings.haptics = !settings.haptics,
        (Zone::Reset, GestureKind::Hold) => *settings = Settings::ORIGINAL,
        _ => {}
    }
}

fn draw(scene: &mut Scene<Zone>, font: &Font, settings: &Settings, touch: &Touch<Zone>, knob: f32) {
    let sliders = [
        (0.0, Zone::Music, "Music", settings.music),
        (1.0, Zone::Effects, "Effects", settings.effects),
    ];
    for (row, zone, name, value) in sliders {
        let area = track(row);
        let bar = Rect::centered(area.center(), (area.w, 6.0));
        let grip = vec2(bar.x + bar.w * value, bar.center().y);
        let size = 11.0 + 4.0 * touch.feel(zone).press + 2.0 * touch.feel(zone).hover;
        scene.text(font, name, (30.0, area.center().y + 6.0), 18.0, INK);
        scene.panel(bar, 3.0, TRACK);
        scene.panel(
            Rect {
                w: bar.w * value,
                ..bar
            },
            3.0,
            GOLD,
        );
        scene.shape(grip, Shape::circle(size, INK));
        scene.drag_zone(zone, area);
    }

    let switch = Rect::new(306.0, 187.0, 54.0, 30.0);
    scene.text(font, "Haptics", (30.0, 208.0), 18.0, INK);
    scene.panel(switch, 15.0, TRACK.mix(Color::hex(0x4FC9A4), knob));
    let center = vec2(switch.x + 15.0 + 24.0 * knob, switch.center().y);
    scene.shape(center, Shape::circle(12.0, INK));
    scene.zone(Zone::Haptics, switch.inset(-7.0));

    let reset = Rect::new(30.0, 270.0, 330.0, 52.0);
    let feel = touch.feel(Zone::Reset);
    // The whole button shrinks a little under the finger, label included.
    let pressed = Group {
        scale: 1.0 - 0.03 * feel.press,
        around: reset.center(),
        ..Group::default()
    };
    scene.group(pressed, |scene| {
        scene.panel(reset, 12.0, Color::hex(0x5B2B36));
        let filled = Rect {
            w: reset.w * feel.hold,
            ..reset
        };
        let progress = Group {
            clip: Some(filled),
            ..Group::default()
        };
        scene.group(progress, |scene| {
            scene.panel(reset, 12.0, Color::hex(0xD5425F))
        });
        let width = font.measure("Hold to reset", 18.0).width;
        let start = reset.center() + vec2(-width / 2.0, 6.0);
        scene.text(font, "Hold to reset", start, 18.0, INK);
        scene.zone(Zone::Reset, reset);
    });
}

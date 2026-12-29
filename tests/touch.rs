//! What a game sees of fingers and the mouse.

use oxirea::prelude::*;
use oxirea::testkit::Stage;
use oxirea::{Modifiers, Pointer};
use GestureKind::{Cancel, Drag, Drop, Hold, Press, Tap};
use PointerPhase::{Cancel as Lost, Down, Hover, Leave, Move, Up};

#[derive(Copy, Clone, Debug, PartialEq)]
enum Zone {
    Button,
    Other,
    Strip,
}

struct Rig {
    stage: Stage,
    touch: Touch<Zone>,
    scene: Scene<Zone>,
}

impl Rig {
    fn new() -> Self {
        let mut scene = Scene::default();
        scene.drag_zone(Zone::Strip, Rect::new(0.0, 200.0, 400.0, 100.0));
        scene.zone(Zone::Button, Rect::new(100.0, 100.0, 120.0, 44.0));
        scene.zone(Zone::Other, Rect::new(300.0, 100.0, 80.0, 44.0));
        let mut rig = Self {
            stage: Stage::blind(400.0, 300.0),
            touch: Touch::default(),
            scene,
        };
        // Register the hit areas before the first scripted press.
        rig.frame();
        rig
    }

    /// Queues steps of one finger.
    fn finger(&mut self, steps: &[(PointerPhase, f32, f32)]) -> &mut Self {
        for &(phase, x, y) in steps {
            self.stage.finger(phase, (x, y));
        }
        self
    }

    /// Runs one frame and returns what happened in it.
    fn frame(&mut self) -> Vec<(Zone, GestureKind)> {
        let (touch, scene) = (&mut self.touch, &self.scene);
        let mut seen = Vec::new();
        self.stage.frame(1.0 / 60.0, &mut |frame| {
            touch.update(frame.input, frame.time);
            seen.extend(touch.gestures().iter().map(|g| (g.zone, g.kind)));
            touch.consume();
            let camera = frame.screen.camera();
            touch.draw(&mut frame.graphics.window(Color::BLACK), scene, camera);
            Flow::Continue
        });
        seen
    }

    fn frames(&mut self, count: usize) -> Vec<(Zone, GestureKind)> {
        (0..count).flat_map(|_| self.frame()).collect()
    }
}

#[test]
fn a_finger_rolling_inside_a_button_still_taps() {
    let mut rig = Rig::new();
    rig.finger(&[
        (Down, 150.0, 120.0),
        (Move, 190.0, 120.0),
        (Up, 190.0, 120.0),
    ]);
    assert_eq!(rig.frame(), [(Zone::Button, Press), (Zone::Button, Tap)]);
}

#[test]
fn sliding_off_a_button_backs_out_of_tap_and_hold() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0)]).frame();
    let mut seen = rig.finger(&[(Move, 150.0, 170.0)]).frame();
    assert_eq!(rig.touch.feel(Zone::Button).press, 0.0);
    assert!(!rig.touch.holding(Zone::Button));
    seen.extend(rig.frames(60));
    seen.extend(rig.finger(&[(Up, 150.0, 170.0)]).frame());
    assert_eq!(seen, [(Zone::Button, Cancel)]);
}

#[test]
fn returning_to_a_button_taps_but_never_holds() {
    let mut rig = Rig::new();
    rig.finger(&[
        (Down, 150.0, 120.0),
        (Move, 150.0, 170.0),
        (Move, 150.0, 120.0),
    ]);
    let mut seen = rig.frames(60);
    seen.extend(rig.finger(&[(Up, 150.0, 120.0)]).frame());
    assert_eq!(seen, [(Zone::Button, Press), (Zone::Button, Tap)]);
}

#[test]
fn resting_becomes_a_hold_after_half_a_second_and_ends_in_a_drop() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0)]);
    assert_eq!(rig.frames(29), [(Zone::Button, Press)]);
    let feel = rig.touch.feel(Zone::Button);
    assert!(rig.touch.holding(Zone::Button) && feel.hold > 0.9 && feel.hold < 1.0);
    let mut seen = rig.frames(3);
    seen.extend(rig.finger(&[(Up, 150.0, 120.0)]).frame());
    assert_eq!(seen, [(Zone::Button, Hold), (Zone::Button, Drop)]);
}

#[test]
fn drags_add_up_to_the_whole_movement() {
    let mut rig = Rig::new();
    let mut seen = rig.finger(&[(Down, 50.0, 250.0)]).frame();
    for step in 1..=10 {
        let x = 50.0 + 3.0 * step as f32;
        seen.extend(rig.finger(&[(Move, x, 250.0)]).frame());
    }
    seen.extend(rig.finger(&[(Up, 95.0, 250.0)]).frame());
    let moved = seen.iter().map(|(_, kind)| match kind {
        Drag(by) => by.x,
        _ => 0.0,
    });
    assert_eq!(moved.sum::<f32>(), 45.0);
    assert_eq!(seen.last(), Some(&(Zone::Strip, Drop)));
}

#[test]
fn a_finger_lifted_on_another_page_cancels() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0)]).frame();
    // Another page runs its own frame and never updates this `Touch`.
    rig.finger(&[(Up, 150.0, 120.0)]);
    rig.stage.frame(1.0, &mut |_| Flow::Continue);
    assert_eq!(rig.frame(), [(Zone::Button, Cancel)]);
    rig.finger(&[(Down, 340.0, 120.0), (Up, 340.0, 120.0)]);
    assert_eq!(rig.frame(), [(Zone::Other, Press), (Zone::Other, Tap)]);
}

#[test]
fn a_finger_held_down_keeps_the_display_awake() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0)]);
    for _ in 0..120 {
        rig.frame();
        assert!(rig.touch.moving());
    }
    rig.finger(&[(Lost, 150.0, 120.0)]).frame();
    rig.frame();
    assert!(!rig.touch.moving());
}

#[test]
fn hover_follows_the_mouse_and_ends_when_it_leaves() {
    let mut rig = Rig::new();
    rig.stage.mouse(Hover, (150.0, 120.0));
    rig.frame();
    assert_eq!(rig.touch.hovered(), Some(Zone::Button));
    assert_eq!(rig.touch.feel(Zone::Button).hover, 1.0);
    rig.stage.mouse(Leave, (150.0, 90.0));
    rig.frame();
    assert_eq!(rig.touch.hovered(), None);
    assert_eq!(rig.touch.feel(Zone::Button).hover, 0.0);
}

#[test]
fn a_drop_names_the_zone_under_the_finger() {
    let mut rig = Rig::new();
    rig.finger(&[
        (Down, 50.0, 250.0),
        (Move, 340.0, 120.0),
        (Up, 340.0, 120.0),
    ]);
    let touch = &mut rig.touch;
    rig.stage.frame(0.1, &mut |frame| {
        touch.update(frame.input, frame.time);
        Flow::Wait
    });
    let last = rig.touch.gestures().last().unwrap();
    assert_eq!((last.zone, last.kind), (Zone::Strip, Drop));
    assert_eq!(
        (last.over, last.at),
        (Some(Zone::Other), vec2(340.0, 120.0))
    );
}

#[test]
fn a_higher_group_wins_the_finger_as_it_wins_the_eye() {
    let mut rig = Rig::new();
    let ship = Rect::new(20.0, 20.0, 20.0, 20.0);
    rig.scene
        .group(Group::ordered(9), |scene| scene.zone(Zone::Button, ship));
    rig.scene
        .group(Group::ordered(4), |scene| scene.zone(Zone::Other, ship));
    rig.scene.zone(Zone::Strip, ship);
    rig.frame();
    rig.finger(&[(Down, 30.0, 30.0)]);
    assert_eq!(rig.frame(), [(Zone::Button, Press)]);
}

#[test]
fn zones_move_and_clip_with_their_group() {
    let mut rig = Rig::new();
    let list = Group {
        offset: vec2(0.0, -30.0),
        clip: Some(Rect::new(0.0, 0.0, 100.0, 50.0)),
        ..Group::default()
    };
    rig.scene.group(list, |scene| {
        scene.zone(Zone::Other, Rect::new(0.0, 60.0, 100.0, 60.0));
    });
    rig.frame();
    // Shown from 30 to 90, of which the clip leaves 30 to 50.
    for (y, zone) in [
        (29.0, None),
        (31.0, Some(Zone::Other)),
        (49.0, Some(Zone::Other)),
        (51.0, None),
    ] {
        rig.stage.mouse(Hover, (50.0, y));
        rig.frame();
        assert_eq!(rig.touch.hovered(), zone, "at {y}");
    }
}

#[test]
fn zones_outside_their_camera_or_clip_cannot_be_touched() {
    let mut rig = Rig::new();
    let full = Rect::new(0.0, 0.0, 400.0, 300.0);
    rig.scene.clear();
    let nowhere = Group {
        clip: Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
        ..Group::default()
    };
    rig.scene.group(nowhere, |scene| {
        scene.zone(Zone::Other, Rect::new(20.0, 20.0, 50.0, 50.0));
    });
    // The inner order 5 wins inside group 1 but cannot put it above group 2.
    rig.scene
        .group(Group::ordered(2), |scene| scene.zone(Zone::Button, full));
    rig.scene.group(Group::ordered(1), |scene| {
        scene.group(Group::ordered(5), |scene| scene.zone(Zone::Other, full));
        scene.zone(Zone::Strip, full);
    });
    let (touch, scene) = (&mut rig.touch, &rig.scene);
    let mut hovered = |x: f32| {
        rig.stage.mouse(Hover, (x, 30.0));
        for _ in 0..2 {
            rig.stage.frame(0.1, &mut |frame| {
                touch.update(frame.input, frame.time);
                let left = Camera::new(full, Rect::new(0.0, 0.0, 100.0, 300.0));
                let off = Camera::new(Rect::new(500.0, 0.0, 9.0, 9.0), full);
                let window = &mut frame.graphics.window(Color::BLACK);
                touch.draw(window, scene, left);
                touch.draw(window, scene, off);
                Flow::Wait
            });
        }
        touch.hovered()
    };
    assert_eq!(hovered(50.0), Some(Zone::Button));
    assert_eq!(hovered(150.0), None);
}

#[test]
fn only_the_primary_button_touches() {
    let mut rig = Rig::new();
    for button in [MouseButton::Right, MouseButton::Middle] {
        for phase in [Down, Up] {
            rig.stage.send(Event::Pointer(Pointer {
                id: PointerId::Mouse(button),
                phase,
                position: vec2(150.0, 120.0),
            }));
        }
    }
    assert_eq!(rig.frame(), []);
    rig.stage.mouse(Down, (150.0, 120.0));
    rig.stage.mouse(Up, (150.0, 120.0));
    assert_eq!(rig.frame(), [(Zone::Button, Press), (Zone::Button, Tap)]);
}

#[test]
fn a_finger_that_comes_down_twice_gave_up_its_first_touch() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0), (Down, 340.0, 120.0)]);
    let seen = [
        (Zone::Button, Press),
        (Zone::Button, Cancel),
        (Zone::Other, Press),
    ];
    assert_eq!(rig.frame(), seen);
}

#[test]
fn a_page_that_is_no_longer_drawn_cannot_be_tapped() {
    let mut rig = Rig::new();
    let touch = &mut rig.touch;
    for _ in 0..2 {
        rig.stage.tap((150.0, 120.0));
        touch.consume();
        rig.stage.frame(0.1, &mut |frame| {
            touch.update(frame.input, frame.time);
            Flow::Wait
        });
    }
    assert_eq!(touch.gestures(), []);
}

#[test]
fn a_key_press_waits_until_it_is_consumed() {
    let mut rig = Rig::new();
    for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
        rig.stage.send(Event::Key {
            key: Key::Space,
            pressed,
            repeat,
            modifiers: Modifiers::default(),
        });
    }
    let touch = &mut rig.touch;
    let mut frame = |touch: &mut Touch<Zone>| {
        rig.stage.frame(0.1, &mut |frame| {
            touch.update(frame.input, frame.time);
            Flow::Wait
        });
    };
    frame(touch);
    frame(touch);
    assert!(touch.pressed(Key::Space) && !touch.pressed(Key::Enter));
    touch.consume();
    frame(touch);
    assert!(!touch.pressed(Key::Space));
}

#[test]
fn a_fixed_step_misses_nothing_between_its_runs() {
    let mut rig = Rig::new();
    rig.finger(&[(Down, 150.0, 120.0), (Up, 150.0, 120.0)]);
    let (touch, scene) = (&mut rig.touch, &rig.scene);
    let mut steps = Vec::new();
    for frame in 0..4 {
        rig.stage.frame(1.0 / 120.0, &mut |now| {
            touch.update(now.input, now.time);
            if frame % 2 == 1 {
                steps.push((touch.tapped(Zone::Button), touch.touched(Zone::Button)));
                touch.consume();
            }
            let camera = now.screen.camera();
            touch.draw(&mut now.graphics.window(Color::BLACK), scene, camera);
            Flow::Continue
        });
    }
    assert_eq!(steps, [(true, true), (false, false)]);
}

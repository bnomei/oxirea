//! When frames run, what clock they see, and which of them reach the screen.

use oxirea::prelude::*;
use oxirea::testkit::Stage;
use oxirea::GraphicsError;
use std::time::Duration;

/// Shows one square through a cached target. `inner` colors the target, `clear` the window.
struct Cached {
    target: Target,
    inner: Scene,
    page: Scene,
}

impl Cached {
    fn new(stage: &mut Stage) -> Self {
        let target = stage.graphics().create_target(8, 8, Filter::Nearest);
        Self {
            target: target.unwrap(),
            inner: Scene::new(),
            page: Scene::new(),
        }
    }

    fn frame(&mut self, stage: &mut Stage, inner: Color, clear: Color) -> bool {
        let area = Rect::new(0.0, 0.0, 8.0, 8.0);
        self.inner.clear();
        self.inner.panel(area, 0.0, inner);
        self.page.clear();
        self.page
            .sprite((4.0, 4.0), Sprite::new(self.target.region()));
        stage.frame(1.0 / 60.0, &mut |frame| {
            let graphics = &mut *frame.graphics;
            graphics
                .target(self.target, Color::BLACK)
                .draw(&self.inner, Camera::new(area, area));
            graphics
                .window(clear)
                .draw(&self.page, frame.screen.camera());
            Flow::Continue
        });
        stage.painted()
    }
}

#[test]
fn a_frame_that_looks_the_same_is_not_painted_again() {
    let mut stage = Stage::new(16.0, 16.0).unwrap();
    let mut cached = Cached::new(&mut stage);
    let (red, blue) = (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
    assert!(cached.frame(&mut stage, red, Color::WHITE));
    assert!(!cached.frame(&mut stage, red, Color::WHITE));
    assert!(
        cached.frame(&mut stage, red, Color::BLACK),
        "the clear color"
    );
    // The window's own recording stays equal; only the picture it shows is new.
    assert!(cached.frame(&mut stage, blue, Color::BLACK), "a target");
    assert_eq!(stage.picture().unwrap().pixel(4, 4), Some(blue));
    assert!(!cached.frame(&mut stage, blue, Color::BLACK));
    stage.finish();
    stage.screen().size = vec2(20.0, 16.0);
    assert!(cached.frame(&mut stage, blue, Color::BLACK), "the size");
    assert_eq!(stage.picture().unwrap().width(), 20);
}

#[test]
fn a_frame_without_the_window_keeps_the_last_picture() {
    let mut stage = Stage::new(4.0, 4.0).unwrap();
    stage.frame(0.0, &mut |frame| {
        frame.graphics.window(Color::rgb(1, 2, 3));
        Flow::Wait
    });
    assert_eq!(stage.frame(0.0, &mut |_| Flow::Wait), Flow::Wait);
    assert!(!stage.painted());
    assert_eq!(
        stage.picture().unwrap().pixel(0, 0),
        Some(Color::rgb(1, 2, 3))
    );
}

#[test]
fn a_scene_kept_for_many_frames_shows_every_change() {
    const LEFT: Rect = Rect::new(0.0, 0.0, 4.0, 4.0);
    const RIGHT: Rect = Rect::new(4.0, 0.0, 4.0, 4.0);
    let [red, green, blue] =
        [(255, 0, 0), (0, 255, 0), (0, 0, 255)].map(|(r, g, b)| Color::rgb(r, g, b));
    let whole = Camera::new(Rect::new(0.0, 0.0, 8.0, 4.0), Rect::new(0.0, 0.0, 8.0, 4.0));
    let mut stage = Stage::new(8.0, 4.0).unwrap();
    // Warm both recording buffers before checking reuse.
    let show = |stage: &mut Stage, scenes: &[&Scene], camera: Camera| {
        for _ in 0..3 {
            stage.frame(0.0, &mut |frame| {
                let mut window = frame.graphics.window(Color::BLACK);
                scenes.iter().for_each(|scene| window.draw(scene, camera));
                Flow::Continue
            });
        }
        assert!(!stage.painted());
        let picture = stage.picture().unwrap();
        [picture.pixel(2, 2).unwrap(), picture.pixel(6, 2).unwrap()]
    };

    let (mut ground, mut above) = (Scene::new(), Scene::new());
    ground.panel(LEFT, 0.0, red);
    for color in [green, blue] {
        above.clear();
        above.panel(RIGHT, 0.0, color);
        assert_eq!(show(&mut stage, &[&ground, &above], whole), [red, color]);
    }
    assert_eq!(show(&mut stage, &[&ground], whole), [red, Color::BLACK]);
    let half = Camera::new(LEFT, LEFT);
    assert_eq!(show(&mut stage, &[&above], half), [Color::BLACK; 2]);
    assert_eq!(show(&mut stage, &[&above], whole), [Color::BLACK, blue]);

    // Shares a draw call with the ground until it is clipped.
    assert_eq!(show(&mut stage, &[&ground, &above], whole), [red, blue]);
    let sliver = Group {
        clip: Some(Rect::new(4.0, 0.0, 1.0, 4.0)),
        ..Group::default()
    };
    above.clear();
    above.group(sliver, |scene| scene.panel(RIGHT, 0.0, blue));
    let both = [&ground, &above];
    assert_eq!(show(&mut stage, &both, whole), [red, Color::BLACK]);

    // Clones can have equal item counts but different draw data.
    let mut copy = ground.clone();
    ground.panel(RIGHT, 0.0, green);
    copy.panel(RIGHT, 0.0, blue);
    assert_eq!(show(&mut stage, &[&ground], whole), [red, green]);
    assert_eq!(show(&mut stage, &[&copy], whole), [red, blue]);

    // Loading or unloading the atlas must invalidate an unchanged sprite draw.
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let region = atlas.add(&Image::filled(4, 4, green).unwrap()).unwrap();
    ground.clear();
    ground.sprite(RIGHT.center(), Sprite::new(region));
    assert_eq!(show(&mut stage, &[&ground], whole), [Color::BLACK; 2]);
    let atlas = stage.graphics().load(atlas).unwrap();
    assert_eq!(show(&mut stage, &[&ground], whole), [Color::BLACK, green]);
    stage.graphics().unload(atlas);
    assert_eq!(show(&mut stage, &[&ground], whole), [Color::BLACK; 2]);

    // Closing the group changes draw order without adding items.
    ground.clear();
    ground.panel(LEFT, 0.0, red);
    ground.group(Group::ordered(-1), |scene| {
        scene.panel(LEFT, 0.0, blue);
        scene.group(Group::default(), |scene| {
            assert_eq!(show(&mut stage, &[scene], whole), [blue, Color::BLACK]);
        });
    });
    assert_eq!(show(&mut stage, &[&ground], whole), [red, Color::BLACK]);
}

#[test]
fn a_retained_view_stops_repainting_after_block_culling() {
    let mut stage = Stage::blind(12., 10.);
    let other = stage
        .graphics()
        .create_target(1, 1, Filter::Nearest)
        .unwrap();
    let copy = stage.graphics().load_effect("copy", "").unwrap();
    let near = Rect::new(0., 0., 8., 8.);
    let far = near.translated((64., 0.));
    let view = Camera::new(near, near.translated((2., 1.)));
    for mut camera in [view, view.with_effect(copy, [0.; 4])] {
        // Each camera starts with a fresh, unmeasured run of two blocks.
        let mut level = Scene::new();
        for (area, color) in [(near, Color::WHITE), (far, Color::rgb(255, 0, 0))] {
            for _ in 0..64 {
                level.panel(area, 0., color);
            }
        }
        let mut draw = |level: &Scene, camera, clear| {
            stage.frame(0., &mut |frame| {
                frame.graphics.target(other, clear);
                frame.graphics.window(Color::BLACK).draw(level, camera);
                Flow::Continue
            });
            stage.painted()
        };
        assert!(draw(&level, camera, Color::BLACK));
        draw(&level, camera, Color::WHITE);
        for clear in [Color::BLACK, Color::WHITE, Color::BLACK, Color::WHITE] {
            assert!(!draw(&level, camera, clear));
        }
        camera.world = far;
        assert!(draw(&level, camera, Color::WHITE));
        level.panel(far, 0., Color::BLACK);
        assert!(draw(&level, camera, Color::WHITE));
        assert!(!draw(&level, camera, Color::WHITE));
    }
}

#[test]
fn a_camera_over_a_large_level_misses_nothing() {
    const VIEW: Rect = Rect::new(0.0, 0.0, 40.0, 40.0);
    let bars = |scene: &mut Scene, bars: std::ops::Range<u16>| {
        for i in bars {
            // Bounds must include the rotated height, not just the original 0.5 units.
            let shape = Shape::rect((60.0, 0.5), Color::rgb(255, i as u8, (i >> 8) as u8));
            let at = vec2(f32::from(i / 64) * 50.0 + f32::from(i % 64), 0.0);
            scene.shape(at, shape.with_angle(std::f32::consts::FRAC_PI_2));
        }
    };
    let clipped = |scene: &mut Scene, count: usize, x: f32| {
        let group = Group {
            clip: Some(Rect::new(0.0, 0.0, 1000.0, 15.0)),
            ..Group::default()
        };
        // Nested identical clips must not leak past the outer group.
        scene.group(group, |scene| {
            scene.group(group, |scene| {
                let panel = Rect::new(x, 0.0, 20.0, 40.0);
                (0..count).for_each(|_| scene.panel(panel, 0.0, Color::BLACK));
            });
        });
    };
    let mut stage = Stage::new(40.0, 40.0).unwrap();
    let mut atlas = AtlasBuilder::new(Filter::Nearest);
    let red = Image::painted(2, 2, |_| Color::rgb(255, 0, 0)).unwrap();
    let red = atlas.add(&red).unwrap();
    stage.graphics().load(atlas).unwrap();
    let record = || {
        let mut scene = Scene::new();
        // Separate matching clips with an unclipped run and three full offscreen blocks.
        clipped(&mut scene, 1, 200.0);
        bars(&mut scene, 0..319);
        clipped(&mut scene, 192, 9000.0);
        clipped(&mut scene, 1, 200.0);
        clipped(&mut scene, 2, 210.0);
        let mirrored = Sprite {
            flip_x: true,
            flip_y: true,
            ..Sprite::new(red).with_size((60.0, 4.0))
        };
        (0..192).for_each(|i| scene.sprite(vec2(400.0, i as f32 * 0.2), mirrored));
        scene
    };
    let mut show = |scene: &Scene, left: f32, top: f32| {
        stage.frame(0.0, &mut |frame| {
            let camera = Camera::new(Rect::new(left, top, 40.0, 40.0), VIEW);
            frame.graphics.window(Color::WHITE).draw(scene, camera);
            Flow::Continue
        });
        stage.picture().unwrap()
    };
    let nothing = show(&Scene::new(), 0.0, 0.0);
    let mut kept = record();
    for (left, top) in [
        (0.0, 0.0),
        (13.0, 2.0),
        (190.0, 0.0),
        (190.0, 20.0),
        (55.0, -65.0),
        (-39.0, 0.0),
        (425.0, 0.0),
        (335.0, 0.0),
    ] {
        let picture = show(&kept, left, top);
        assert_ne!(picture, nothing);
        // A fresh recording has no cached bounds, so it draws without block culling.
        assert_eq!(picture, show(&record(), left, top), "{left} {top}");
        show(&kept, left, top);
    }
    // Append across a partial block after caching bounds for the full blocks.
    let mut fresh = record();
    for scene in [&mut kept, &mut fresh] {
        bars(scene, 320..600);
    }
    let picture = show(&kept, 245.0, 0.0);
    assert_ne!(picture, nothing);
    assert_eq!(picture, show(&fresh, 245.0, 0.0));
}

#[test]
fn the_clock_never_jumps() {
    let mut stage = Stage::blind(4.0, 4.0);
    let mut tick = |delta: f32, flow: Flow, event: Option<Event>| {
        if let Some(event) = event {
            stage.send(event);
        }
        let mut time = Time::default();
        stage.frame(delta, &mut |frame| {
            time = frame.time;
            flow
        });
        (
            (time.delta * 1000.0).round(),
            (time.elapsed * 1000.0).round(),
        )
    };
    assert_eq!(tick(5.0, Flow::Continue, None), (0.0, 0.0));
    assert_eq!(tick(0.020, Flow::Continue, None), (20.0, 20.0));
    assert_eq!(tick(3.0, Flow::Wait, None), (100.0, 3020.0), "a stall");
    assert_eq!(tick(2.0, Flow::Continue, None), (17.0, 5020.0), "a rest");
    let suspended = tick(0.010, Flow::Continue, Some(Event::Suspended));
    assert_eq!(suspended, (10.0, 5030.0));
    let resumed = tick(900.0, Flow::Continue, Some(Event::Resumed));
    assert_eq!(resumed, (17.0, 5047.0), "minutes in the background");
}

#[test]
fn a_suspended_game_saves_but_neither_paints_nor_continues() {
    let mut stage = Stage::new(4.0, 4.0).unwrap();
    let mut saved = false;
    let mut game = |frame: &mut Frame<'_>| {
        saved |= frame.input.events().contains(&Event::Suspended);
        frame.graphics.window(Color::WHITE);
        Flow::Continue
    };
    stage.send(Event::Suspended);
    assert_eq!(stage.frame(0.0, &mut game), Flow::Wait);
    assert!(!stage.painted());
    // A stage can force a callback that the windowed host would defer until resume.
    stage.send(Event::Pasted(None));
    assert_eq!(stage.frame(0.0, &mut game), Flow::Wait);
    assert!(!stage.painted(), "nothing but its return ends a suspension");
    stage.send(Event::Resumed);
    assert_eq!(stage.frame(0.0, &mut game), Flow::Continue);
    assert!(saved && stage.painted());
}

#[test]
fn closing_ends_the_game_unless_it_refuses() {
    let mut stage = Stage::blind(4.0, 4.0);
    stage.send(Event::CloseRequested);
    let kept = stage.frame(0.0, &mut |frame| {
        assert!(frame.input.close_requested());
        frame.host.keep_open();
        Flow::Continue
    });
    assert_eq!(kept, Flow::Continue);
    stage.send(Event::CloseRequested);
    assert_eq!(stage.frame(0.0, &mut |_| Flow::Wait), Flow::Exit);
    let pause = Flow::WaitFor(Duration::from_secs(1));
    assert_eq!(stage.frame(0.0, &mut |_| pause), pause);
    stage.send(Event::Suspended);
    assert_eq!(stage.frame(0.0, &mut |_| pause), Flow::Wait);
    stage.send(Event::CloseRequested);
    let closed = stage.frame(0.0, &mut |_| pause);
    assert_eq!(closed, Flow::Exit, "a minimized window can be closed");
}

#[test]
fn focus_and_the_clipboard_reach_the_game() {
    let mut stage = Stage::blind(4.0, 4.0);
    assert_eq!(stage.copied(), None);
    let mut focused = Vec::new();
    for event in [Event::Focused(false), Event::Focused(true)] {
        stage.send(event);
        stage.frame(0.0, &mut |frame| {
            focused.push(frame.screen.focused);
            frame.host.copy("a seed");
            frame.host.waker().wake();
            assert!(frame.host.native_view().is_null());
            Flow::Wait
        });
    }
    assert_eq!(focused, [false, true]);
    assert_eq!(stage.copied(), Some("a seed"));
}

#[test]
fn a_blind_stage_accepts_everything_and_shows_nothing() {
    let mut stage = Stage::blind(4.0, 4.0);
    let graphics = stage.graphics();
    let mut target = graphics.create_target(2, 2, Filter::Nearest).unwrap();
    graphics.resize_target(&mut target, 3, 3).unwrap();
    graphics.load_effect("none", "not even GLSL").unwrap();
    stage.frame(0.0, &mut |frame| {
        frame.graphics.window(Color::WHITE);
        Flow::Wait
    });
    stage.finish();
    assert!(stage.painted());
    let none = Err(GraphicsError::Driver(
        "a blind stage has no pictures".into(),
    ));
    assert_eq!(stage.graphics().capture(target), none);
    assert_eq!(stage.picture(), none);
}

#[test]
fn a_full_glyph_page_starts_over_with_the_next_frame() {
    let font = Font::from_bytes(include_bytes!("../assets/Cantarell-Regular.ttf")).unwrap();
    let mut stage = Stage::new(64.0, 64.0).unwrap();
    let texts = |sizes: std::ops::Range<u32>, last: f32| {
        let mut scene = Scene::new();
        for size in sizes {
            let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789@&%$";
            scene.text(&font, alphabet, (-9000.0, 0.0), size as f32, Color::BLACK);
        }
        // Isolate the final glyph so a cache miss leaves its batch empty.
        scene.panel(Rect::new(0.0, 0.0, 1.0, 1.0), 0.0, Color::WHITE);
        scene.text(&font, "H", (10.0, 60.0), last, Color::BLACK);
        scene
    };
    let mut show = |scenes: &[&Scene]| {
        let flow = stage.frame(0.0, &mut |frame| {
            let camera = frame.screen.camera();
            let mut window = frame.graphics.window(Color::WHITE);
            scenes.iter().for_each(|scene| window.draw(scene, camera));
            Flow::Wait
        });
        let pixels = stage.picture().unwrap().pixels().to_vec();
        (flow, pixels.contains(&0), pixels)
    };
    let (one, many) = (texts(0..0, 32.0), texts(190..256, 64.0));
    let letter = show(&[&one]);
    assert!(matches!(letter, (Flow::Wait, true, _)));
    assert_eq!(show(&[&one]), letter);
    // Exhaust the 4096 × 4096 page before the visible glyph.
    assert!(matches!(show(&[&many]), (Flow::Continue, false, _)));
    // Reusing texels after a reset must not corrupt the original label.
    let mut hidden = Scene::new();
    hidden.text(&font, "OX", (-9000.0, 0.0), 32.0, Color::BLACK);
    assert_eq!(show(&[&one, &hidden]), letter);
}

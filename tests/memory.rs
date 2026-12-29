//! What happens when the machine has no memory left for a picture.
//!
//! Alone in its file, because the limit it sets holds for the whole process.
#![cfg(target_os = "linux")]
#![allow(unsafe_code)]

use oxirea::prelude::*;
use oxirea::{testkit::Stage, GraphicsError};

/// Limits extra address space to `spare` bytes, assuming 4 KiB pages in `/proc/self/statm`.
fn limit_memory(spare: u64) {
    let pages = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: u64 = pages.split(' ').next().unwrap().parse().unwrap();
    let limit = libc::rlimit {
        rlim_cur: pages * 4096 + spare,
        rlim_max: libc::RLIM_INFINITY,
    };
    // SAFETY: The call only reads the limit it is given.
    let result = unsafe { libc::setrlimit(libc::RLIMIT_AS, &limit) };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
}

#[test]
fn a_picture_without_memory_is_an_error_the_game_survives() {
    let mut stage = Stage::new(8.0, 8.0).unwrap();
    limit_memory(256 << 20);
    // The driver must support this size so the 1 GiB RGBA target fails at allocation.
    let result = stage.graphics().create_target(16384, 16384, Filter::Linear);
    assert!(
        matches!(result, Err(GraphicsError::Driver(_))),
        "{result:?}"
    );
    let small = stage.graphics().create_target(8, 8, Filter::Linear);
    let mut scene = Scene::new();
    scene.sprite((4.0, 4.0), Sprite::new(small.unwrap().region()));
    scene.panel(Rect::new(0.0, 0.0, 4.0, 8.0), 0.0, Color::BLACK);
    stage.frame(0.0, &mut |frame| {
        let camera = frame.screen.camera();
        frame.graphics.window(Color::WHITE).draw(&scene, camera);
        Flow::Wait
    });
    let picture = stage.picture().unwrap();
    let row = [picture.pixel(1, 1), picture.pixel(6, 1)];
    assert_eq!(row, [Some(Color::BLACK), Some(Color::WHITE)]);
}

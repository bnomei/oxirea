# Changelog

All notable public API changes to Oxirea are documented here. The crate follows
[Cargo SemVer](https://doc.rust-lang.org/cargo/reference/semver.html).

## 0.1.1 — 2026-12-24

### Fixed

- On iOS, connecting a noninteractive display can no longer take the game view or interrupt
  gameplay. Only the owning application scene forwards lifecycle events. When it disconnects,
  a new application scene can resume the same game without restarting it.

## 0.1.0 — 2026-12-24

First release of `oxirea-for-games`. Import the library as `oxirea`.

### Added

- `run` opens a window on macOS and Linux and fills the screen on iOS. `Flow` tells it when to
  draw next, and a `Waker` ends a rest from any thread.
- `Scene` records sprites, shapes, strokes, text and touch zones as plain data. Groups move,
  scale, fade, clip and sort what is recorded inside them.
- `Graphics` loads atlases, effects and offscreen targets, and paints a window or target only
  when its recording changed.
- `Touch` turns fingers and the mouse into presses, taps, holds, drags and drops.
- `testkit::Stage` plays a game without a window, with scripted input and pictures to compare.

# Oxirea documentation

Use Oxirea to open a window, draw 2D scenes and learn what the player touched. These pages start
with the reader's job. Rustdoc and the source remain the exact API reference.

## Choose a path

- Start with the [game loop in the README](../README.md#a-whole-game-loop) for the smallest
  program that draws and reacts.
- Read [vision and scope](concepts/vision-and-scope.md) to decide what belongs in Oxirea, what
  stays in the game, and how an ECS or a signal graph connects.
- Read the [performance model](concepts/performance-model.md) before you tune a game or measure
  one.
- Follow the [lessons](../src/examples/mod.rs) in order. Each is a doctest, from a first frame to
  a whole small game. `cargo doc --all-features --open` shows them as pages.
- Run the [examples](../examples) to see real windows.

## Documentation contract

Each kind of text has one place:

- The README holds one complete program, which compiles as a doctest.
- Ownership, errors, panics and lifetimes are documented on the public item they belong to, with a
  short `# Examples` section where a signature is not enough.
- Lessons live in `src/examples`, one module per lesson, grouped into tiers. A lesson is a doctest
  that checks its own claim on a test stage.
- Programs that need a window live in `examples/`. Regression checks live in `tests/`.

Check all of it with:

```bash
cargo test --doc --all-features --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features --locked
cargo build --examples --locked
```

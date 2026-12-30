# Build for the web

Oxirea 0.4 adds experimental browser support. Keep your Rust `main` and `oxirea::run`
callback. Building for `wasm32-unknown-unknown` selects WebGL 2 automatically. Native
builds need no browser tools or Cargo features.

## Install the tools

Run these commands in your game's directory or in the Oxirea checkout for Pond:

```bash
rustup target add wasm32-unknown-unknown
cargo tree --target wasm32-unknown-unknown -i wasm-bindgen --depth 0
```

Install `wasm-bindgen-cli` with the **exact version** printed by `cargo tree`. For
example, for `wasm-bindgen v0.2.130`:

```bash
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

If the tool reports a version mismatch after a dependency update, check the version
again and reinstall the matching CLI.

## Make an HTML page for your game

These commands use the `color-switch` binary from the [quickstart](../../README.md#quickstart).
For your own game, replace `color-switch` in both places with your Cargo binary name.

```bash
cargo build --release --target wasm32-unknown-unknown --bin color-switch
wasm-bindgen --target web --no-typescript --out-dir dist --out-name game \
    target/wasm32-unknown-unknown/release/color-switch.wasm
```

Save this as `dist/index.html`. The module starts Rust's `main` when you call `init()`.
Oxirea adds the canvas to the document body, so leave the canvas out of the HTML.

```html
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Color switch</title>
<style>
  body { margin: 0; min-height: 100dvh; display: grid; place-items: center; }
</style>
<body>
  <script type="module">
    import init from './game.js';
    await init();
  </script>
</body>
</html>
```

Serve the directory over HTTP. For example, with [uv](https://docs.astral.sh/uv/):

```bash
uv run --no-project python -m http.server 8000 --directory dist
```

Open <http://localhost:8000> in a WebGL 2 browser. Click the blue panel to turn it gold.
Opening `index.html` directly from disk can block module loading. To host the game,
serve the entire `dist` directory, including `game.js`, `game_bg.wasm` and `snippets/`.
Configure the server to send `.wasm` files as `application/wasm`.

When distributing your game, include the notices for its dependencies. The browser
build uses `unicode-ident` through `wasm-bindgen`. Keep its [Unicode notice](../LICENSE-UNICODE)
with the game or its documentation.

## Run Pond from a checkout

After installing the tools, run these commands from the Oxirea repository root:

```bash
scripts/build_web_example.sh pond
uv run --no-project python -m http.server 8000 --directory target/web/pond
```

Open <http://localhost:8000> and tap the water to feed the fish. The script builds the
example locally and copies [the HTML template](../../scripts/web.html), which also shows
loading and error messages. Replace `pond` in both commands to run another example.

## What changes in a browser

- `run` returns after startup. The browser schedules frames and Oxirea pauses the game
  while the tab is hidden. Keep game state in the frame callback.
- The canvas fits the configured size to the available space. Use `frame.screen` for
  the actual dimensions. Desktop fullscreen and icon requests have no effect, and
  `Host::native_view()` returns null.
- Embed local assets with `include_bytes!` or `include_str!`. Check game dependencies
  that use threads, filesystem paths or native sockets for browser support.
- Clipboard access depends on browser permissions. If the WebGL context is lost,
  reload the page to restart.

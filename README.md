# Layr

Layr is a local-first photo editor built with Rust, Leptos, WebAssembly and WebGL2. Open or paste a photo, work in layers, and export a PNG, JPEG or WebP. Projects are saved in IndexedDB in the browser where you edit them.

The editor includes crop and transform, adjustments and filters, brush and eraser, editable text, masks, clone and healing brushes, and liquify. The Elements browser uses Iconify for online search. Placed artwork is embedded in the project for offline use.

## Run locally

Install Rust, the WebAssembly target and Trunk. From the project root, run:

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --version 0.22.2 --locked
trunk serve --locked --dist target/dev-dist
```

Open [Layr on localhost](http://127.0.0.1:8080/).

## Build a release

```sh
trunk build --release --locked
```

Serve the generated `dist/` directory over HTTPS. After the first cache installation, the app and saved projects can reopen offline. Windows builds also include `Open Layr.exe` for running the release on loopback.

## Verification

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --target wasm32-unknown-unknown --locked -- -D warnings
cargo fmt --all -- --check
```

See [PLAN.md](PLAN.md) for the architecture, browser checks and measured export timings.

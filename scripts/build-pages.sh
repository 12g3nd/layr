#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v rustup >/dev/null; then
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 https://sh.rustup.rs \
        | sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
fi
export RUSTUP_TOOLCHAIN=1.98.0
rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --target wasm32-unknown-unknown --no-self-update

# Use the upstream Linux release binaries so Pages can spend its build time compiling Layr.
tools_dir="$(mktemp -d)"
trap 'rm -rf -- "$tools_dir"' EXIT
export PATH="$tools_dir/bin:$PATH"
mkdir -p "$tools_dir/bin"

install_release() {
    local name="$1" version="$2" url="$3" digest="$4"
    local archive="$tools_dir/$name.tar.gz" unpacked="$tools_dir/$name"
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "$url" -o "$archive"
    printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --status
    mkdir "$unpacked"
    tar -xzf "$archive" -C "$unpacked"
    local binary
    binary="$(find "$unpacked" -type f -name "$name" -print -quit)"
    install -m 755 "$binary" "$tools_dir/bin/$name"
    test "$("$name" --version)" = "$name $version"
}

install_release trunk 0.22.2 \
    https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-musl.tar.gz \
    4a90216d93c553f3d8b7401fce0dee588e0fb1eb1c6a379ebac81fabe820f25b
install_release wasm-bindgen 0.2.130 \
    https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz \
    9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f

# Fetch host dependencies as well. The offline packaging hook generates sw.js.
cargo fetch --locked
trunk build --release --locked --offline
test -s dist/index.html
test -s dist/sw.js
rm -f -- 'dist/Open Layr' dist/.trunk-lock

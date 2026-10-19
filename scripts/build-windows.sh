#!/usr/bin/env bash
# Cross-compile the release exe for Windows on macOS and zip it into dist/.
# Needs (one-time): brew install rustup lld llvm@21; rustup toolchain install stable -t x86_64-pc-windows-msvc;
# cargo install --locked cargo-xwin (downloads the MSVC CRT + Windows SDK on first build).
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/opt/llvm@21/bin:/opt/homebrew/opt/lld/bin:$PATH"
TARGET=x86_64-pc-windows-msvc
cargo xwin build --release --target "$TARGET"
mkdir -p dist
cp "target/$TARGET/release/game-projector.exe" dist/
(cd dist && rm -f game-projector.zip && zip -9 -q game-projector.zip game-projector.exe)
ls -la dist/game-projector.zip

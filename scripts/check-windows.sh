#!/usr/bin/env bash
# Type-check (and clippy) Game Projector for Windows from macOS/Linux, without a Windows
# toolchain: builds std from source for the MSVC target (check only, nothing is linked).
# Needs: rustup component add rust-src
set -euo pipefail
cd "$(dirname "$0")/.."
export GP_SKIP_RESOURCES=1   # build.rs: no resource compiler here
export RUSTC_BOOTSTRAP=1     # -Zbuild-std on a stable toolchain
TARGET=x86_64-pc-windows-msvc
cargo check -Zbuild-std=std,panic_abort --target "$TARGET"
cargo clippy -Zbuild-std=std,panic_abort --target "$TARGET" -- -D warnings

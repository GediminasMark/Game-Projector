//! Game Projector: pick a running game, pick the monitor output that goes to the capture card,
//! press Start. The game window is captured with Windows Graphics Capture and drawn fullscreen on
//! that output, GPU to GPU, with no compositing, encoding or CPU copies.
//!
//! On macOS it builds a preview of the control window only: `src/preview/` stands in for the
//! Windows modules with made-up games and monitors, and nothing is captured or shown.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(any(windows, test))]
mod cards;
#[cfg(any(windows, target_os = "macos"))]
mod chat;
#[cfg(any(windows, target_os = "macos"))]
mod config;
#[cfg_attr(target_os = "macos", path = "preview/cover.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod cover;
#[cfg_attr(target_os = "macos", path = "preview/hud.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod hud;
#[cfg(any(windows, target_os = "macos", test))]
mod layout;
#[cfg_attr(target_os = "macos", path = "preview/media.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod media;
#[cfg(any(windows, test))]
mod picture;
#[cfg_attr(target_os = "macos", path = "preview/projector.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod projector;
#[cfg(any(windows, target_os = "macos"))]
mod shared;
#[cfg(any(windows, target_os = "macos"))]
mod song;
#[cfg_attr(target_os = "macos", path = "preview/sys.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod sys;
#[cfg_attr(target_os = "macos", path = "preview/tray.rs")]
#[cfg(any(windows, target_os = "macos"))]
mod tray;
#[cfg(any(windows, target_os = "macos"))]
mod twitch;
#[cfg(any(windows, target_os = "macos"))]
mod ui;
#[cfg(any(windows, target_os = "macos"))]
mod update;
#[cfg(windows)]
mod video;

#[cfg(any(windows, target_os = "macos"))]
fn main() -> eframe::Result {
    ui::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("game-projector runs on Windows only");
}

//! Game Projector: pick a running game, pick the monitor output that goes to the capture card,
//! press Start. The game window is captured with Windows Graphics Capture and drawn fullscreen on
//! that output, GPU to GPU, with no compositing, encoding or CPU copies.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod alerts;
#[cfg(windows)]
mod config;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod layout;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod projector;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod twitch;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;

#[cfg(windows)]
fn main() -> eframe::Result {
    ui::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("game-projector runs on Windows only");
}

//! Platform-independent types the control window shares with `sys` and the projector.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::config::{CaptureMode, Corner};
use crate::layout::{Crop, Scale};

/// A top-level window that can be captured.
#[derive(Clone, Debug)]
pub struct GameWindow {
    /// The HWND as an integer (HWND isn't `Send`).
    pub hwnd: usize,
    pub title: String,
    /// Executable file name, e.g. `cs2.exe`.
    pub exe: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    /// e.g. `\\.\DISPLAY2`.
    pub device: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
    /// Refresh rate in Hz (0 if unknown).
    pub hz: u32,
}

impl Monitor {
    pub fn label(&self, index: usize) -> String {
        let name = self.device.trim_start_matches(r"\\.\");
        let primary = if self.primary { " · pagrindinis" } else { "" };
        let hz = if self.hz > 0 { format!(" @ {} Hz", self.hz) } else { String::new() };
        format!("{}. {name} — {}×{}{hz}{primary}", index + 1, self.width, self.height)
    }
}

/// Settings the UI can change while the projector runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Opts {
    pub mode: CaptureMode,
    pub client_only: bool,
    pub hdr: bool,
    pub cursor: bool,
    pub scale: Scale,
    pub crop: Crop,
    pub hud_corner: Corner,
    pub hud_offset: Option<[f32; 2]>,
    pub hud_people: bool,
    pub chat_secs: u32,
}

/// What the UI and the projector thread share.
#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    pub running: AtomicBool,
    /// New frames captured and presented in the last second (the game's fps).
    pub fps: AtomicU32,
    /// Captured frames in the last second that were replaced by a newer one before we drew them.
    pub dropped: AtomicU32,
    /// Average time from the frame's capture to our draw in the last second, in microseconds.
    pub latency_us: AtomicU32,
    /// The game's window (HWND as integer) while it's followed, else 0.
    pub game: AtomicUsize,
    /// Something of ours covers the output's desktop (`cover`): with nothing to show the projector's window gets out of its way.
    pub cover: AtomicBool,
    /// Another window (executable, HWND) picked while running: the projector takes it and switches over.
    pub pick: Mutex<Option<(String, usize)>>,
    /// The in-game box can be dragged now (it takes the mouse and shows without a game too).
    pub hud_edit: AtomicBool,
    /// Where the box was dropped, until the UI has put it into the settings.
    pub hud_spot: Mutex<Option<(Corner, [f32; 2])>>,
    pub status: Mutex<String>,
    pub opts: Mutex<Opts>,
}

impl Shared {
    pub fn set_status(&self, s: impl Into<String>) {
        if let Ok(mut st) = self.status.lock() {
            *st = s.into();
        }
    }

    /// The last second in one line.
    pub fn stats(&self) -> String {
        let fps = self.fps.load(Ordering::Relaxed);
        let dropped = self.dropped.load(Ordering::Relaxed);
        let ms = self.latency_us.load(Ordering::Relaxed) as f32 / 1000.0;
        format!("{fps} fps · praleista {dropped}/s · vėlavimas {ms:.1} ms")
    }

    pub fn opts(&self) -> Opts {
        self.opts.lock().map(|o| *o).unwrap_or_default()
    }
}

pub struct Params {
    /// The game's executable, to find its window again after it closes.
    pub exe: String,
    /// The window picked in the list, used first while it's alive.
    pub hint: Option<usize>,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

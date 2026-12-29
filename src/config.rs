//! Remembered choices: %APPDATA%\GameProjector\config.json.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::{Crop, Scale};

/// What to capture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureMode {
    /// The monitor when the game covers it (fullscreen), else the window.
    #[default]
    Auto,
    Window,
    Monitor,
}

impl CaptureMode {
    pub const ALL: [CaptureMode; 3] = [CaptureMode::Auto, CaptureMode::Window, CaptureMode::Monitor];

    pub fn label(self) -> &'static str {
        match self {
            CaptureMode::Auto => "Auto (fullscreen → monitorius)",
            CaptureMode::Window => "Langas",
            CaptureMode::Monitor => "Visas monitorius",
        }
    }
}

/// What the output shows while there is no game on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Idle {
    /// Nothing of ours: the Windows desktop.
    #[default]
    Desktop,
    Black,
    Picture,
}

impl Idle {
    pub const ALL: [Idle; 3] = [Idle::Desktop, Idle::Black, Idle::Picture];

    pub fn label(self) -> &'static str {
        match self {
            Idle::Desktop => "Darbalaukis (nieko nedengti)",
            Idle::Black => "Juodas ekranas",
            Idle::Picture => "Mano paveikslėlis arba animacija",
        }
    }
}

/// Where the in-game box goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub fn is_left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }

    pub fn is_top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }

    pub const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

    pub fn label(self) -> &'static str {
        match self {
            Corner::TopLeft => "Viršus, kairė",
            Corner::TopRight => "Viršus, dešinė",
            Corner::BottomLeft => "Apačia, kairė",
            Corner::BottomRight => "Apačia, dešinė",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Executable of the last game (preselected next time if it's running).
    pub last_exe: Option<String>,
    /// Device name of the output monitor (e.g. `\\.\DISPLAY2`).
    pub output_device: Option<String>,
    /// What the output shows without a game, and the owner's picture or video for it.
    pub idle: Idle,
    pub picture: Option<PathBuf>,
    /// Draw the mouse cursor into the capture.
    pub cursor: bool,
    /// Minimise this window after Start.
    pub minimize_on_start: bool,
    pub capture_mode: CaptureMode,
    /// Window capture: only the game's client area, without title bar and borders.
    pub client_only: bool,
    /// Capture HDR games in FP16 and tone-map to SDR (only when the game's monitor has HDR on).
    pub hdr: bool,
    pub scale: Scale,
    pub crop: Crop,
    /// Tray icon; minimising hides the window to the tray.
    pub tray: bool,
    /// The in-game box (fps, latency) over the game, only for the player.
    pub hud: bool,
    pub hud_corner: Corner,
    /// Where the box was dragged to: distance from that corner as a part of the monitor's size. `None`: in the corner.
    pub hud_offset: Option<[f32; 2]>,
    /// The box also lists who is in the chat.
    pub hud_people: bool,
    /// How long a chat message stays in the box, in seconds.
    pub chat_secs: u32,
    /// Connect to Twitch when the app starts (set after the first successful sign-in).
    pub twitch_auto: bool,
    /// The stream PC (name or IP address) that shows what plays here, with Apex Watcher on it. Empty: off.
    pub song_to: String,
    /// Start projecting (waiting for `last_exe`) as soon as the app opens.
    pub start_on_launch: bool,
    /// Update from GitHub Releases (CI builds only).
    pub auto_update: bool,
    /// Private repo only: a fine-grained GitHub token with read access to the repo's contents.
    pub github_token: String,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            last_exe: None,
            output_device: None,
            idle: Idle::default(),
            picture: None,
            cursor: false,
            minimize_on_start: true,
            capture_mode: CaptureMode::Auto,
            client_only: true,
            hdr: true,
            scale: Scale::Fit,
            crop: Crop::default(),
            tray: true,
            hud: false,
            hud_corner: Corner::default(),
            hud_offset: None,
            hud_people: true,
            chat_secs: 20,
            twitch_auto: false,
            song_to: String::new(),
            start_on_launch: false,
            auto_update: true,
            github_token: String::new(),
        }
    }
}

fn path() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("GameProjector");
    Some(dir.join("config.json"))
}

impl Config {
    pub fn load() -> Config {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, text);
        }
    }
}

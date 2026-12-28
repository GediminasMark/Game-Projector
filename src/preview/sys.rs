//! macOS preview of the control window: made-up games and monitors, no system changes.

pub use crate::shared::{GameWindow, Monitor};

pub fn list_windows(prefer_exe: Option<&str>) -> Vec<GameWindow> {
    let mut out: Vec<GameWindow> = [
        ("Counter-Strike 2", "cs2.exe"),
        ("Cyberpunk 2077", "Cyberpunk2077.exe"),
        ("ELDEN RING", "eldenring.exe"),
        ("Minecraft 1.21 – Singleplayer", "javaw.exe"),
        (
            "Žaidimas su labai ilgu pavadinimu, kuris netelpa į vieną sąrašo eilutę lange",
            "ilgas-pavadinimas.exe",
        ),
    ]
    .iter()
    .enumerate()
    .map(|(i, (title, exe))| GameWindow {
        hwnd: i + 1,
        title: (*title).into(),
        exe: (*exe).into(),
    })
    .collect();
    out.sort_by_key(|w| Some(w.exe.as_str()) != prefer_exe);
    out
}

pub fn list_monitors() -> Vec<Monitor> {
    let monitor = |n: u32, left, width, height, hz| Monitor {
        device: format!(r"\\.\DISPLAY{n}"),
        left,
        top: 0,
        width,
        height,
        primary: n == 1,
        hz,
    };
    vec![monitor(1, 0, 2560, 1440, 165), monitor(2, 2560, 1920, 1080, 60)]
}

/// Every made-up game is on the main monitor (pick it as the output to see the warning).
pub fn monitor_of(_h: usize) -> Option<String> {
    Some(r"\\.\DISPLAY1".into())
}

pub fn boost_priority() -> Option<&'static str> {
    Some("peržiūra (macOS)")
}

pub fn pick_picture() -> Option<std::path::PathBuf> {
    Some("/Users/me/Pictures/fonas.png".into())
}

pub fn hide_main_window() {}

pub fn main_window_visible() -> bool {
    true
}

pub fn autostart_enabled() -> bool {
    false
}

pub fn set_autostart(_on: bool) -> Result<(), String> {
    Err("Peržiūroje (macOS) neveikia".into())
}

pub fn open_url(url: &str) {
    if url.starts_with("https://") {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
}

/// No DPAPI here: the Twitch sign-in is never written to disk.
pub fn protect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

pub fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    None
}

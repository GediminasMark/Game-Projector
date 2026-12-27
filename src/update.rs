//! Self-update from GitHub Releases.
//!
//! CI (`.github/workflows/build.yml`) builds every push to `main` and publishes it as a release
//! tagged `build-<run number>` with `game-projector.exe` attached. It bakes two values into the
//! exe: `GP_REPO` (`owner/repo`) and `GP_BUILD` (its own tag). Builds without them (local `cargo
//! build`) never update themselves.
//!
//! A background thread asks for the latest release at start and every few hours. When its tag
//! differs from ours, it downloads the exe, checks size and SHA-256 (GitHub's asset `digest`),
//! and swaps files: running exe → `game-projector.old.exe`, new one → our path (Windows lets a
//! running exe be renamed). The UI then restarts us when the projector isn't running. The old
//! file is deleted at the next start.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::projector::Shared;

/// `owner/repo`, set by CI.
pub const REPO: Option<&str> = option_env!("GP_REPO");
/// This build's release tag, set by CI.
pub const BUILD: Option<&str> = option_env!("GP_BUILD");

const ASSET: &str = "game-projector.exe";
const EVERY: Duration = Duration::from_secs(6 * 3600);
/// Refuse anything bigger (a wrong asset, a broken release).
const MAX_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Not a CI build, or turned off.
    Off(&'static str),
    Checking,
    UpToDate,
    Downloading(String),
    /// Files swapped; restart to run `tag`.
    Ready(String),
    Error(String),
}

pub struct Updater {
    pub phase: Mutex<Phase>,
    /// Check now (UI button).
    pub poke: AtomicBool,
    pub enabled: AtomicBool,
    /// For a private repo: a fine-grained token with read access to its contents.
    pub token: Mutex<String>,
}

impl Updater {
    pub fn phase(&self) -> Phase {
        self.phase.lock().map(|p| p.clone()).unwrap_or(Phase::Off(""))
    }

    fn set(&self, p: Phase, ui: &eframe::egui::Context) {
        if let Ok(mut ph) = self.phase.lock() {
            *ph = p;
        }
        ui.request_repaint();
    }
}

pub fn version() -> String {
    match BUILD {
        Some(b) => format!("{} ({b})", env!("CARGO_PKG_VERSION")),
        None => format!("{} (vietinis build)", env!("CARGO_PKG_VERSION")),
    }
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_file_name("game-projector.old.exe")
}

/// Remove what the last update left behind.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
        let _ = std::fs::remove_file(exe.with_extension("new"));
    }
}

pub fn spawn(enabled: bool, token: String, shared: std::sync::Arc<Shared>, ui: eframe::egui::Context) -> std::sync::Arc<Updater> {
    let first = if REPO.is_none() || BUILD.is_none() {
        Phase::Off("vietinis build – neatnaujinamas")
    } else {
        Phase::UpToDate
    };
    let up = std::sync::Arc::new(Updater {
        phase: Mutex::new(first),
        poke: AtomicBool::new(true),
        enabled: AtomicBool::new(enabled),
        token: Mutex::new(token),
    });
    if let (Some(repo), Some(build)) = (REPO, BUILD) {
        let me = up.clone();
        let _ = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || run(repo, build, &me, &shared, &ui));
    }
    up
}

fn run(repo: &str, build: &str, up: &Updater, shared: &Shared, ui: &eframe::egui::Context) {
    // Let the app settle before the first check.
    std::thread::sleep(Duration::from_secs(5));
    let mut last = Instant::now() - EVERY;
    loop {
        let due = last.elapsed() >= EVERY || up.poke.swap(false, Ordering::SeqCst);
        let ready = matches!(up.phase(), Phase::Ready(_));
        // The new version is in place: switch to it while nothing is projected and the control
        // window is in the tray. With the window open, its update section offers a button.
        if ready && !shared.running.load(Ordering::SeqCst) && !crate::sys::main_window_visible() {
            restart(true);
        }
        if due && !ready {
            last = Instant::now();
            if !up.enabled.load(Ordering::SeqCst) {
                up.set(Phase::Off("išjungta nustatymuose"), ui);
            } else {
                up.set(Phase::Checking, ui);
                let token = up.token.lock().map(|t| t.trim().to_string()).unwrap_or_default();
                let p = match check(repo, build, &token, up, ui) {
                    Ok(p) => p,
                    Err(e) => Phase::Error(e),
                };
                up.set(p, ui);
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn agent() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!("game-projector/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn get(http: &ureq::Agent, url: &str, token: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut req = http.get(url).header("Accept", accept).header("X-GitHub-Api-Version", "2022-11-28");
    if !token.is_empty() {
        // ureq drops it on the redirect to the storage host, which would reject it.
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    let r = req.call().map_err(|e| format!("GitHub nepasiekiamas: {e}"))?;
    match r.status().as_u16() {
        200 => Ok(r),
        404 => Err("nerasta release'ų (privatus repo be token'o?)".into()),
        401 | 403 => Err(format!("GitHub atmetė užklausą ({})", r.status())),
        s => Err(format!("GitHub atsakė {s}")),
    }
}

fn check(repo: &str, build: &str, token: &str, up: &Updater, ui: &eframe::egui::Context) -> Result<Phase, String> {
    let http = agent();
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let release: Value = get(&http, &url, token, "application/vnd.github+json")?
        .into_body()
        .read_json()
        .map_err(|e| format!("release JSON: {e}"))?;
    let tag = release
        .get("tag_name")
        .and_then(|t| t.as_str())
        .ok_or("release be tag'o")?
        .to_string();
    if tag == build {
        return Ok(Phase::UpToDate);
    }
    let asset = release
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|a| a.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(ASSET)))
        .ok_or_else(|| format!("{tag} neturi {ASSET}"))?;
    let api_url = asset.get("url").and_then(|u| u.as_str()).ok_or("asset be url")?;
    let size = asset.get("size").and_then(|s| s.as_u64()).unwrap_or(0);
    let digest = asset
        .get("digest")
        .and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_lowercase);
    if size == 0 || size > MAX_BYTES {
        return Err(format!("netinkamas failo dydis ({size} B)"));
    }

    up.set(Phase::Downloading(tag.clone()), ui);
    let bytes = get(&http, api_url, token, "application/octet-stream")?
        .into_body()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .map_err(|e| format!("parsisiuntimas nutrūko: {e}"))?;
    if bytes.len() as u64 != size {
        return Err(format!("gauta {} B, tikėtasi {size} B", bytes.len()));
    }
    let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    match digest {
        Some(d) if d != hash => return Err("SHA-256 nesutampa – atnaujinimas atmestas".into()),
        Some(_) => {}
        None => return Err("release neturi SHA-256 (digest) – atnaujinimas atmestas".into()),
    }
    if bytes.get(..2) != Some(b"MZ") {
        return Err("parsisiųstas failas nėra exe".into());
    }
    swap(&bytes)?;
    Ok(Phase::Ready(tag))
}

/// Put `bytes` where the running exe is, keeping the running one as `.old.exe`.
fn swap(bytes: &[u8]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("exe kelias: {e}"))?;
    let new = exe.with_extension("new");
    let old = old_path(&exe);
    std::fs::write(&new, bytes).map_err(|e| format!("nepavyko įrašyti {}: {e}", new.display()))?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(&exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(format!("nepavyko pervadinti veikiančio exe: {e}"));
    }
    if let Err(e) = std::fs::rename(&new, &exe) {
        // Put ourselves back.
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("nepavyko įdėti naujo exe: {e}"));
    }
    Ok(())
}

/// Start the (new) exe with our arguments, then leave. The child inherits our elevation.
/// `hidden`: come back in the tray, as we were.
pub fn restart(hidden: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--tray").collect();
    if hidden {
        args.push("--tray".into());
    }
    if std::process::Command::new(exe).args(&args).spawn().is_ok() {
        std::process::exit(0);
    }
}

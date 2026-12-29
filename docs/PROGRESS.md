# Game Projector – goals, what is done, what is left

> Updated 2026-12-29. Update this file with every significant change (in the same commit).
> Technical details for agents are in [`CLAUDE.md`](../CLAUDE.md), usage in [`README.md`](../README.md).

## 1. What it is for

A dual-PC stream setup on Windows. The game runs on the gaming PC, whose second GPU output goes over HDMI into a **capture card** in the stream PC. Game Projector takes the window of the chosen game and shows it fullscreen on that output, so OBS on the stream PC only needs the capture card as a source.

## 2. Goals (in order of priority)

1. **One button.** Start the app, pick the game, Start. Next time the game is already picked.
2. **Doesn't hurt the game.** Frames stay on the GPU the whole way, no encoding, no CPU copies, high GPU priority like OBS.
3. **Never takes focus** from the game and **never touches the game's process**: no DLL hook, so anti-cheats have nothing to object to.
4. **Small and light:** Rust, no Electron, no browser engine.
5. **Updates without moving files around:** push to GitHub, and the app on Windows updates itself.

## 3. Main decisions and why

| Decision | Why | Rejected |
|---|---|---|
| Windows Graphics Capture (WGC) | Official API, also used by OBS, not blocked by anti-cheats | Game hook (DLL injection): risk of a ban. DXGI Duplication: whole monitor only |
| Output over HDMI into a capture card | Lowest latency, nothing to install on the stream PC | Network (NVENC + SRT/NDI): 30–80 ms and encoding |
| D3D11 flip-model swap chain, own Win32 window | Direct GPU path, full control (topmost, no-activate) | wgpu: an extra layer without benefit |
| The output stays an extended desktop with our window on it | Taking a display off the desktop (`Windows.Devices.Display.Core`) needs the "Remove display from desktop" switch, which the owner's Windows doesn't have (checked 2026-12-28; documented for Enterprise, Pro for Workstations, IoT Enterprise) | EDID override that marks the card as a specialized display: fragile |
| egui (glow) control window | Small, fast, the same Rust | Electron/WebView |
| No Twitch alerts (removed 2026-12-28) | OBS on the stream PC already shows them, here they would be duplicates | Direct2D banners + EventSub (code in commit `72023ac`) |
| Self-update through GitHub Releases | Push → CI → release → the app updates itself | Google Drive "Sync" folder (used before, no longer needed) |
| Administrator manifest | Realtime GPU priority without stutter (like OBS) | `asInvoker`: still possible if UAC gets in the way |

## 4. What is done

### 2026-10-14 – first version
- Control window: output monitor, game list with search and the ★ last game, Start/Stop, status and fps.
- Projector: WGC window capture → own texture → letterbox → fullscreen on the output. The window is topmost and takes no focus; the app remembers the choices.
- Twitch alerts: Device Code sign-in, DPAPI, EventSub (7 event types), reconnect, animated banner with a queue, test alert.

### 2026-10-14…19 – work around the first run (untested on Windows at the time)
- **Auto capture mode:** when the game covers the whole monitor, the monitor is captured (more reliable for fullscreen games).
- **Automatic re-attach** to the game by its exe: when the game closes the output turns black, when it is back so is the picture.
- **HDR → SDR:** FP16 capture, tone mapping, sRGB.
- **Diagnostics:** fps, dropped frames per second, capture → draw latency.
- **Crop and scaling** modes (Fit / Fill / Stretch / Integer), split out into `layout.rs` with tests.
- **Tray** and **start with Windows** (scheduled task with highest privileges, `--tray`).
- **Build on a Mac:** `scripts/build-windows.sh` with cargo-xwin.
- Separately, `firmware/`: ESP32 "key presser" (USB and BLE keyboard variants). Not related to the projector app.

### 2026-12-27 – updates from GitHub
- `.github/workflows/build.yml`: fmt, clippy `-D warnings`, tests, release build. **Every push to `main` publishes release `build-<number>`.**
- `src/update.rs`: checks at start and every 6 h, downloads the new exe, verifies size, SHA-256 and the MZ header, swaps the exe and restarts when the projector isn't running and the window is in the tray. Rolls back on failure.
- In the settings: version, update automatically, check now, restart now, token for a private repo.
- `install.ps1`: first installation from the latest release, Start menu shortcut.
- Project moved from `GameCapture` to `Game-Projector` with its git history.

### 2026-12-28 – GitHub repo, in-game box, icon
- Public repo [`GediminasMark/Game-Projector`](https://github.com/GediminasMark/Game-Projector) created. The first CI run passed and published `build-1`.
- `firmware/*/build/` removed from git and added to `.gitignore` (the files stay on disk only; they are still in the old history).
- Preview of the control window on a Mac (`cargo run`, `src/preview/`): the real window with made-up games and monitors, no capture, no saved settings. Common types moved to `src/shared.rs`.
- **Twitch alerts removed:** the owner shows them with OBS on the stream PC.
- Game list text aligned left.
- **Box over the game** (`src/hud.rs`, in the settings, off by default): LIVE and viewer count, who is in the chat, fps and latency, Twitch chat messages (20 s by default) with animations. A separate window, doesn't interfere with the game, not hidden from capture. While it is on, Auto captures only the game window.
- **Twitch** came back for the box only: chat (EventSub), viewers and people in the chat (Helix every 30 s). Follow, sub, gift, bits, raid and channel points appear in the box as small coloured cards (for the owner only; viewers get alerts from OBS).
- **App icon** (two screens, a gamepad on the front one; the owner's pick of 4; `assets/`, drawn by `scripts/make-icon.py`): exe, window, tray.
- **Output without a game** (`src/cover.rs`, off by default): a black screen or the owner's picture instead of the desktop, also before Start, while waiting for a game and while it is minimised.
- **Animation on the output without a game** (`src/video.rs`): the same setting takes a video too (MP4…): looped, no sound, stands still while a game is shown. The owner's own is `wallpapers/live-wallpaper-1920x1080.mp4` in their private brand repo.
- **The in-game box can be dragged** anywhere on the game's monitor (button in the settings); the place is remembered relative to the nearest corner.
- **Switching games without Stop/Start:** the list stays usable while running, a click switches the picture (before, the list was locked).
- Everything on GitHub is in English from now on; the app's UI stays Lithuanian.

### 2026-12-29 – what plays, for the stream's scene "Music"
- `src/media.rs` reads the song from Windows (YouTube in a browser, any player), `src/song.rs` sends it to Apex Watcher on the stream PC (private repo `Apex-Watcher`), which shows it on a plate in the top right corner of the scene. Off until the stream PC's name is in the settings; nothing is sent while the scene is closed.
- **Channel points for the stream's mascot:** what viewers buy goes over the same connection (`song::Orders`, filled by `twitch.rs`), also while the scene is closed; Apex Watcher keeps it until the mascot is on screen. It needs the Twitch sign-in here and the stream PC's name in the settings. The app also tells whether Twitch reports purchases, so that the mascot invites viewers only then.

## 5. What is verified and what is not

| Verified | Not verified |
|---|---|
| **On real Windows with Apex fullscreen (owner, 2026-12-28, `build-7`):** picture on the stream PC, the box shows over the game and doesn't get into the stream, the game didn't slow down, Twitch sign-in | Each Twitch event type separately (sub, gift, bits, raid, channel points) |
| Self-update from GitHub | HDR games |
| Unit tests (`layout`, `cards`, `chat`), clippy, CI and releases | Tray and start with Windows |
| Look of the box (CI artifact `hud-preview`) | Other games, monitor capture (Auto without the box) |
| | `build-8` changes on real Windows: icon, output kept on top, "minimised" status, tray with Smooth |
| Reading a real player's song from Windows as administrator (CI test); the way to the plate with made-up songs (macOS preview) | The song from YouTube in the owner's browser: title, cover, place |
| Purchases: unit test, and made-up ones through Apex Watcher to the mascot | A real channel points purchase from Twitch to the mascot |
| | Switching games while running, dragging the in-game box, black screen/picture/animation on the output |

## 6. What is left (in order)

1. **Compatibility with Smooth** (github.com/fursonek/smooth, replaces the taskbar and Alt+Tab, runs without administrator rights). The owner's case, no picture on the stream PC with Smooth running, is not solved yet: waiting for what the status and fps show with `build-8`.
   - `src/tray.rs` lets its `TaskbarCreated` and icon clicks through.
   - While our window (administrator) is in front, Windows gives Smooth no keys, so its Alt+Tab doesn't work there.
   - Smooth 0.6 minimises exclusive fullscreen games (its issue 902), and a minimised window delivers no frames: `projector.rs` says so in the status.
   - Smooth keeps its bar above all windows: `projector.rs` raises the output window above other topmost ones every second.
2. Watch whether anything breaks during real streams.
3. **Smart App Control** can block the unsigned exe. Options: turn SAC off, or sign with Azure Artifact Signing (can be added to CI).
4. The song on the stream: the owner types the stream PC's name into the settings, then check with YouTube.
5. Channel points: the owner updates the app, then one real purchase as a check.
6. Known gaps: a changed monitor layout needs Stop/Start; on hybrid-GPU laptops capture and output must be on the same adapter.

## 7. Open questions to the owner

- What next: game audio over HDMI, a privacy screen, OBS control and status in the box?

## 8. Rules for agents (short)

- Delivering a change to the owner = **commit + push to `main`**. CI must stay green, because every `main` build goes straight to the owner's PC.
- Before pushing: `cargo fmt`, clippy for the Windows target (`scripts/check-windows.sh` from Mac/Linux), tests.
- No `unwrap`/`expect` where it can fail at runtime. Frames always stay on the GPU. No heavy dependencies (tokio, browser engine).
- Update this file (sections 4–7) in the same commit.

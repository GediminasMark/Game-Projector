# Game Projector — instructions for agents

## What this is
A one-button Windows tool for a **dual-PC stream setup**. The owner (GMark) games on the
gaming PC; its second GPU output goes over HDMI into a **capture card** in the stream PC.
Game Projector captures one chosen game window and shows it fullscreen on that output,
so the stream PC's OBS just shows the capture card. Stream alerts
are not its job: the owner has them in OBS on the stream PC.

Goals, in order: works with one click, never hurts game performance, never steals focus
from the game, stays small (no Electron/CEF, no encoding, no CPU copies).

The UI talks Lithuanian (the owner's language).

## Status
**Start every session by reading [`docs/PROGRESS.md`](docs/PROGRESS.md)**: goals, decisions, what
is done, what is verified and what is not, the ordered to-do list and open questions to the owner.
Update its sections 4–7 in the same commit as your change.

In short (2026-12-28): type-checks and passes clippy for `x86_64-pc-windows-msvc`, unit tests pass,
and `build-7` **works on the owner's PC** (Apex fullscreen: capture, in-game box, Twitch sign-in, self-update). HDR, tray and autostart are unconfirmed. CI is green and publishes releases (public repo `GediminasMark/Game-Projector`).

## Architecture
| File | Role |
|---|---|
| `src/main.rs` | Entry; picks the Windows modules, or on macOS the preview ones |
| `src/shared.rs` | Platform-independent types shared by the UI, `sys` and the projector (`GameWindow`, `Monitor`, `Opts`, `Shared`, `Params`) |
| `src/preview/` | macOS only: stand-ins for `sys`, `projector`, `tray` with made-up games and monitors, so the control window (`src/ui.rs`, unchanged) can be tried on a Mac with `cargo run`. Captures nothing, saves nothing. A new `sys`/`projector`/`tray` function used by the UI needs a stand-in here |
| `src/ui.rs` | eframe/egui (glow) control window: output monitor (with Hz), game list (search, ★ last game), Start/Stop (with nothing picked: waits for the last game), clicking another game while running switches to it (`Shared.pick`), status + diagnostics (fps, dropped/s, capture→draw latency), Settings (applied live via `Shared.opts`, config saved on change). `--tray` arg (logon task) starts hidden |
| `src/tray.rs` | Tray icon on its own thread + hidden window: click shows the control window, menu Show/Exit, tooltip fps, re-added on `TaskbarCreated`. Minimised control window hides itself to the tray |
| `src/hud.rs` | Optional in-game box for the player (`Config::hud`, off by default): own thread + layered click-through topmost window in the corner of the game's monitor. Header (live, viewers, who is in the chat, fps, latency) + chat cards. Direct2D/DirectWrite on a DIB → `UpdateLayeredWindow` (per-pixel alpha), redrawn only while something moves or changes. Shown only while the game (`Shared.game`) is in the foreground. "Nutempti langelį" in Settings (`Shared.hud_edit`) drops `WS_EX_TRANSPARENT` so it can be dragged; the drop comes back through `Shared.hud_spot` and is saved as `hud_corner` + `hud_offset` (`layout::to_corner`/`from_corner`). No injection, no `WDA_EXCLUDEFROMCAPTURE` (looks like a cheat): instead `App::opts` turns `Auto` into window capture while it's on. Its test draws the box for real; CI keeps the pictures as artifact `hud-preview` |
| `src/cover.rs` | "Išvestis be žaidimo" (`Config::idle`): own thread + topmost window over the output's desktop, black, the owner's picture (GDI) or animation (`src/video.rs`). Lies right under the projector's window, which hides itself while it has no picture to show (`Shared.cover`). Only on the monitor the owner chose, never the primary one |
| `src/video.rs` | Plays the owner's animation for `cover`: WinRT `MediaPlayer` in frame server mode (loop, muted, hardware decoding) → our swap chain. Paused while the projector's window is visible. Its test plays `assets/test-red.mp4` on CI |
| `src/picture.rs` | Platform-independent, unit-tested: reads the picture file (`image` crate: PNG, JPEG, WebP, BMP) and scales it to cover the screen |
| `src/cards.rs` | Platform-independent, unit-tested: the chat cards' animation (fade/slide in, glide, fade out) |
| `src/chat.rs` | Platform-independent, unit-tested: `Feed` (recent messages, viewer count, people in the chat), EventSub notification → `Line` (all event texts) |
| `src/twitch.rs` | Device Code sign-in (`CLIENT_ID`: Public client, no secret), refresh, tokens in `%APPDATA%\GameProjector\twitch.dat` (DPAPI). EventSub WebSocket for `channel.chat.message` and the events (follow, subs, gifts, bits, raid, channel points; ones Twitch refuses are only reported); every 30 s Helix `/streams` (viewers) and `/chat/chatters`. Fills `chat::Feed` |
| `src/song.rs` | "Kas groja" (`Config::song_to`: the stream PC's name or IP, empty = off): own thread connects to Apex Watcher there (TCP 28197, plain JSON lines on the home network), which says `1`/`0` whether the scene "Music" is open; only then the song (title, artist, place, small JPEG cover) is read and sent. What viewers buy with channel points (`Orders`, filled by `twitch.rs`) goes the same way at any time, for the stream's mascot. `tidy` cleans YouTube titles. Platform-independent, unit-tested |
| `src/media.rs` | What Windows says is playing (`GlobalSystemMediaTransportControls`, any browser or player). Its test plays a real clip on CI. `src/preview/media.rs` makes songs up on macOS |
| `src/layout.rs` | Platform-independent, unit-tested: scaling modes (`Fit`/`Fill`/`Stretch`/`Integer` with point sampling) and crop rectangle |
| `src/projector.rs` | Own thread + own Win32 window. Follows the game by exe: window closes → black output, re-attach when it's back (`sys::find_window`, largest non-minimised window). Every 1 s re-decides `Want` (window vs monitor — `CaptureMode::Auto` = monitor when the game covers it — and HDR via DisplayConfig advanced colour + SDR white level) and re-attaches on change. Window capture copies only the client area (`sys::client_area`) then the user crop. HDR: FP16 capture, shader divides by SDR white, knee roll-off, sRGB encode. WGC capture (free-threaded frame pool, 3 buffers; `FrameArrived` sets an event the loop waits on with `MsgWaitForMultipleObjects`, 50 ms timeout so Stop and settings apply on a static picture; `MinUpdateInterval` 1 ms) → copy into own texture → fullscreen triangle (HLSL compiled at runtime with D3DCompile) letterboxed → flip-model swap chain (3 buffers) `Present(0)` per captured frame, DWM shows the newest at vsync. `SetGPUThreadPriority(7)` like OBS. The fps counter = captured frames per second. Window: `WS_POPUP`, topmost, `WS_EX_NOACTIVATE` + `WM_MOUSEACTIVATE → MA_NOACTIVATE` (never takes focus), no cursor |
| `src/sys.rs` | Win32 helpers: window list (EnumWindows, skips cloaked/tool windows), monitors, `monitor_of`, CPU + GPU scheduling priority (`D3DKMTSetProcessSchedulingPriorityClass`, realtime then high) |
| `src/config.rs` | `%APPDATA%\GameProjector\config.json` |
| `src/update.rs` | Self-update from GitHub Releases. CI bakes `GP_REPO`/`GP_BUILD` (via `option_env!`); without them updates are off. Thread: check `releases/latest` at start + every 6 h (or on "Tikrinti dabar"); tag ≠ ours → download asset `game-projector.exe` through the API URL (works for private repos with `github_token`), verify size + SHA-256 (asset `digest`, required) + `MZ`, swap files (running exe → `game-projector.old.exe`, new → exe path; rollback on failure). Restarts itself (`--tray`) when the projector isn't running and the control window is hidden; otherwise the Settings button "Perkrauti dabar". `clean_up()` at start deletes `.old.exe` |
| `assets/`, `scripts/make-icon.py` | App icon (exe, window, tray), drawn by the script (Pillow); change the script, not the files |
| `build.rs` | Embeds the icon and manifest (MSVC builds only): `requireAdministrator` (needed for GPU priority, like OBS) + PerMonitorV2 DPI |

## Build and run
On Windows (MSVC toolchain): `cargo build --release`, run `target\release\game-projector.exe`
(UAC prompt: it requires admin). `cargo run` from a non-elevated terminal fails with error 740.
Or `.\build.ps1`, which builds and copies the exe to `dist\`.
CI: `.github/workflows/build.yml` (windows-latest): fmt, clippy `-D warnings`, tests, release build on
every push/PR. **Every push to `main` publishes release `build-<run number>`** with
`game-projector.exe`; installed copies update themselves from it (`src/update.rs`). So shipping a
change to the owner = commit + push to `main`. Don't break `main`: CI must stay green.
First install on Windows: `install.ps1 -Repo owner/repo [-Token …]` (see README).

**Build the exe on the owner's Mac (local testing only):** `scripts/build-windows.sh` (cargo-xwin,
MSVC target; the owner accepted the MSVC CRT/SDK license) → `dist/game-projector.zip`. Such a local
build has no `GP_REPO`/`GP_BUILD`, so it never updates itself. The owner's Windows PC gets new
versions from GitHub Releases now; the old Google Drive "Sync" hand-off is no longer needed.

Type-check from macOS/Linux without Windows (what was used so far):
`scripts/check-windows.sh` (needs rust-src: `rustup component add rust-src`; uses
`RUSTC_BOOTSTRAP=1 cargo check -Zbuild-std --target x86_64-pc-windows-msvc`).

## Next steps (agreed or open with the owner)
1. Done 2026-12-28: first real run on Windows (see `docs/PROGRESS.md` section 5).
2. Done 2026-10-14 (untested on Windows): auto re-attach, Auto capture mode, HDR→SDR, diagnostics,
   crop + scaling, tray + start with Windows (scheduled task `Game Projector`, highest privileges,
   `--tray`). Smart App Control blocks the unsigned exe (owner told: turn SAC off, or sign with
   Azure Artifact Signing).
3. Twitch alerts were removed 2026-12-28 (duplicates of OBS on the stream PC); last version in commit `72023ac`. Twitch is now only for the owner's in-game box (chat, viewers, people, small event cards), never on the output: test it live.
4. Known gaps: output monitor layout changes
   need Stop/Start, hybrid-GPU laptops (capture and output must share an adapter).

## Conventions
- Keep it lean: no new heavy deps (no tokio, no browser engine). Threads + sync I/O.
- No `unwrap`/`expect` in shipped code paths that can fail at runtime; errors go to the
  status line.
- Everything visual on the output stays on the GPU; never read frames back to the CPU.
- Format with `cargo fmt` (`rustfmt.toml`: max_width 140). Run clippy for the Windows target.
- Everything written on GitHub is in English: commit messages, release notes, PRs, issues, reviews,
  comments, and comments in code (owner's rule, 2026-12-28). The app's UI and replies to the owner stay Lithuanian.

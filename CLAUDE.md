# Game Projector — instructions for agents

## What this is
A one-button Windows tool for a **dual-PC stream setup**. The owner (GMark) games on the
gaming PC; its second GPU output goes over HDMI into a **capture card** in the stream PC.
Game Projector captures one chosen game window and shows it fullscreen on that output,
so the stream PC's OBS just shows the capture card. It also draws **Twitch alerts**
(follow, sub/resub/gift, bits, raid, channel points) on that output, so no browser
sources or Streamlabs are needed.

Goals, in order: works with one click, never hurts game performance, never steals focus
from the game, stays small (no Electron/CEF, no encoding, no CPU copies).

The UI talks Lithuanian (the owner's language). Alert texts are English (viewers see them;
all in `src/alerts.rs::from_event`).

## Status
**Start every session by reading [`docs/PROGRESS.md`](docs/PROGRESS.md)**: goals, decisions, what
is done, what is verified and what is not, the ordered to-do list and open questions to the owner.
Update its sections 4–7 in the same commit as your change.

In short (2026-12-28): type-checks and passes clippy for `x86_64-pc-windows-msvc`, unit tests pass,
but it has **never been run on real Windows**, CI is green and publishes releases (public repo `GediminasMark/Game-Projector`), Twitch is untested
against the live API.

## Architecture
| File | Role |
|---|---|
| `src/main.rs` | Entry; everything is `#[cfg(windows)]` |
| `src/ui.rs` | eframe/egui (glow) control window: output monitor (with Hz), game list (search, ★ last game), Start/Stop (with nothing picked: waits for the last game), status + diagnostics (fps, dropped/s, capture→draw latency), Settings (applied live via `Shared.opts`, config saved on change), Twitch section. `--tray` arg (logon task) starts hidden |
| `src/tray.rs` | Tray icon on its own thread + hidden window: click shows the control window, menu Show/Exit, tooltip fps, re-added on `TaskbarCreated`. Minimised control window hides itself to the tray |
| `src/layout.rs` | Platform-independent, unit-tested: scaling modes (`Fit`/`Fill`/`Stretch`/`Integer` with point sampling) and crop rectangle |
| `src/projector.rs` | Own thread + own Win32 window. Follows the game by exe: window closes → black output, re-attach when it's back (`sys::find_window`, largest non-minimised window). Every 1 s re-decides `Want` (window vs monitor — `CaptureMode::Auto` = monitor when the game covers it — and HDR via DisplayConfig advanced colour + SDR white level) and re-attaches on change. Window capture copies only the client area (`sys::client_area`) then the user crop. HDR: FP16 capture, shader divides by SDR white, knee roll-off, sRGB encode. WGC capture (free-threaded frame pool, 3 buffers; `FrameArrived` sets an event the loop waits on with `MsgWaitForMultipleObjects`, 16 ms timeout for alert animation; `MinUpdateInterval` 1 ms) → copy into own texture → fullscreen triangle (HLSL compiled at runtime with D3DCompile) letterboxed → flip-model swap chain (3 buffers) `Present(0)` per captured frame, DWM shows the newest at vsync. `SetGPUThreadPriority(7)` like OBS. The fps counter = captured frames per second. Window: `WS_POPUP`, topmost, `WS_EX_NOACTIVATE` + `WM_MOUSEACTIVATE → MA_NOACTIVATE` (never takes focus), no cursor |
| `src/overlay.rs` | Direct2D/DirectWrite on the same D3D11 device, drawing into swap chain buffer 0: alert banner, slide-in 0.35 s, 5 s total, queue with a gap. The projector resets D3D state each frame because D2D leaves its own |
| `src/twitch.rs` | Device Code Grant sign-in (Public client, no secret), validate/refresh, tokens in `%APPDATA%\GameProjector\twitch.dat` encrypted with DPAPI. EventSub WebSocket (`tungstenite` + native-tls/SChannel), keepalive 10 s with 15 s socket read timeout, `session_reconnect` handled, backoff reconnect. HTTP via `ureq` 3 (native-tls, `http_status_as_error(false)`) |
| `src/alerts.rs` | Platform-independent: `Alert`, `Kind` (colours), capped `Queue`, `from_event` (EventSub → text) |
| `src/sys.rs` | Win32 helpers: window list (EnumWindows, skips cloaked/tool windows), monitors, `monitor_of`, CPU + GPU scheduling priority (`D3DKMTSetProcessSchedulingPriorityClass`, realtime then high), DPAPI, `open_url` |
| `src/config.rs` | `%APPDATA%\GameProjector\config.json` |
| `src/update.rs` | Self-update from GitHub Releases. CI bakes `GP_REPO`/`GP_BUILD` (via `option_env!`); without them updates are off. Thread: check `releases/latest` at start + every 6 h (or on "Tikrinti dabar"); tag ≠ ours → download asset `game-projector.exe` through the API URL (works for private repos with `github_token`), verify size + SHA-256 (asset `digest`, required) + `MZ`, swap files (running exe → `game-projector.old.exe`, new → exe path; rollback on failure). Restarts itself (`--tray`) when the projector isn't running and the control window is hidden; otherwise the Settings button "Perkrauti dabar". `clean_up()` at start deletes `.old.exe` |
| `build.rs` | Embeds manifest (MSVC builds only): `requireAdministrator` (needed for GPU priority, like OBS) + PerMonitorV2 DPI |

EventSub subscriptions: `channel.follow` v2 (broadcaster + moderator = self),
`channel.subscribe`, `channel.subscription.message`, `channel.subscription.gift`,
`channel.cheer`, `channel.raid` (`to_broadcaster_user_id`),
`channel.channel_points_custom_reward_redemption.add`. Scopes in `twitch::SCOPES`.
Gifted `channel.subscribe` events (`is_gift`) are dropped; the gift event announces them.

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
1. **First real run on Windows** and fix what breaks. Check: game list, output window
   lands on the right monitor at the right size, fps counter, no focus stealing, test
   alert button draws the banner.
2. Done 2026-10-14 (untested on Windows): auto re-attach, Auto capture mode, HDR→SDR, diagnostics,
   crop + scaling, tray + start with Windows (scheduled task `Game Projector`, highest privileges,
   `--tray`). Smart App Control blocks the unsigned exe (owner told: turn SAC off, or sign with
   Azure Artifact Signing). Open question to the owner: remove Twitch, or keep it and add an in-game
   overlay (viewer count, chat via `channel.chat.message` + `user:read:chat`, events) as a
   click-through topmost window on the game monitor with `WDA_EXCLUDEFROMCAPTURE` — no DLL
   injection (anti-cheat).
3. Twitch first sign-in with the owner's Client ID (dev.twitch.tv/console, **Public** client).
4. Known gaps: output monitor layout changes
   need Stop/Start, hybrid-GPU laptops (capture and output must share an adapter).

## Conventions
- Keep it lean: no new heavy deps (no tokio, no browser engine). Threads + sync I/O.
- No `unwrap`/`expect` in shipped code paths that can fail at runtime; errors go to the
  status line, the projector keeps running when only the overlay fails.
- Everything visual on the output stays on the GPU; never read frames back to the CPU.
- Format with `cargo fmt` (`rustfmt.toml`: max_width 140). Run clippy for the Windows target.

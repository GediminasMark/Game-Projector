# Game Projector

Shows the window of a chosen game fullscreen on another display: the HDMI output that goes into the stream PC's capture card.
One button: start it, pick the game, press **Start**. The app's own interface is in Lithuanian; its labels are quoted below as they appear.

- Capture: **Windows Graphics Capture** (the same API as OBS "Window Capture (Windows 10+)"). No DLL hook, nothing is loaded into the game.
- Output: a D3D11 flip-model swap chain on the chosen monitor. Frames stay on the GPU the whole way: no encoding, no CPU copies.
- The output window is borderless and topmost, never takes focus and shows no cursor. When the aspect ratios differ, black bars are added.
- Sets high CPU and realtime GPU scheduling priority at start (like OBS running as administrator), so capture doesn't stutter when the game uses the GPU at 100 %.
- Remembers the last game (★) and the output monitor in `%APPDATA%\GameProjector\config.json`.

## How to use

1. Connect the second GPU output to the capture card. In the Windows display settings it must be **Extend**, not Duplicate. Resolution and refresh rate must match the card's input, e.g. 1920×1080 @ 60.
2. Run the game in **Borderless / Windowed fullscreen**. Exclusive fullscreen can give a black picture, and a minimised game gives none at all.
3. Run `game-projector.exe` (it asks for administrator rights), choose the output and the game, then press **Start** or double-click the game.
4. In OBS on the stream PC the capture card simply shows the clean game picture.

To show another game, click it in the list: no Stop and Start needed. When the game closes, the output turns black; when the game is back, so is the picture.

## Output without a game

*Nustatymai → Išvestis be žaidimo* (Settings → Output without a game): what the output shows while no game is on it or the game is minimised. The Windows desktop, a black screen (*Juodas ekranas*) or your own picture or animation (*Mano paveikslėlis arba animacija*: PNG, JPEG, WebP or BMP, scaled to fill the screen; or a video such as MP4, played in a loop without sound and paused while a game is shown). It works as long as the app is running, in the tray too.

## Box over the game

*Nustatymai → Langelis virš žaidimo* (Settings → Box over the game). Only you see it: viewer count, who is in the chat, the latest chat messages, small cards for events (follow, sub, gift, bits, raid, channel points), fps and latency. It is a separate transparent window: nothing is loaded into the game and clicks go through it. It can't be seen over true exclusive fullscreen.

To move it, press **Nutempti langelį į kitą vietą** (Drag the box elsewhere), drag it with the mouse and press **Palikti čia** (Leave it here). Until then it takes clicks; afterwards they go through it again.

For the chat press **Prisijungti su Twitch** (Sign in with Twitch) and confirm the code in the browser. Twitch only gives the names of people who are signed in and in the chat.

## What plays, on the stream

*Nustatymai → Kas groja – į stream kompiuterį* (Settings → What plays, to the stream PC): the name (`name.local`) or IP address of the stream PC. The app reads the song from Windows (YouTube in a browser or any player, the same as next to the volume buttons) and sends title, artist, place and cover to the owner's Apex Watcher there, which shows them on the stream. They are sent only while that scene is open, unencrypted, over your own network. Empty: off.

## Installation and updates

Every push to `main` builds the exe on GitHub and publishes it as release `build-<number>` (`.github/workflows/build.yml`). The installed app checks the releases itself (at start and every 6 hours), downloads the new exe, verifies its SHA-256 and replaces itself. It restarts when the projector isn't running and its window is hidden in the tray. An open window has the button **Perkrauti dabar** (Restart now).

First installation on Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/GediminasMark/Game-Projector/main/install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -Repo GediminasMark/Game-Projector
```

The app is installed into `%LOCALAPPDATA%\Programs\GameProjector` and appears in the Start menu. Turn on **Paleisti kartu su Windows** (Start with Windows) in the settings.

**Private repo:** needs a fine-grained token with *Contents: read* for that repo. Pass it with `install.ps1 -Token <token>` (saved in the app's config) or enter it in the settings (*Nustatymai → GitHub token*). Downloading `install.ps1` from a private repo needs the same token, or copy the file by hand.

Updates only work in CI builds (they have `GP_REPO` and `GP_BUILD` baked in). A local `cargo build` never replaces itself.

## Build

Needs Rust (MSVC toolchain) and Windows 10 1903+ (Windows 11 is best: only there can the yellow capture border be turned off).

```powershell
.\build.ps1          # cargo build --release, then copies the exe to dist\
.\dist\game-projector.exe
```

Or without Rust on Windows: push to GitHub and `.github/workflows/build.yml` builds `game-projector.exe` (Releases, or Actions → artifact).
Type-check from macOS/Linux: `scripts/check-windows.sh`. On a Mac `cargo run` opens the control window with made-up games and captures nothing.

`cargo run` from a non-administrator terminal on Windows fails (error 740, "requires elevation"), because the manifest asks for administrator rights. Run the exe directly, or the terminal as administrator. If you don't need them, change `requireAdministrator` to `asInvoker` in `build.rs`: everything works, only without the GPU priority.

## Structure

What each file does is described in [`CLAUDE.md`](CLAUDE.md#architecture); goals, decisions and status are in [`docs/PROGRESS.md`](docs/PROGRESS.md).

## Known limits

- HDR games are converted to SDR for the output. Not yet confirmed on a real HDR setup.
- After changing the Windows display layout, press Stop and Start.
- With two GPUs in the computer, the game, the capture and the output must be on the same adapter.

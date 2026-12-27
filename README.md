# Game Projector

Rodo pasirinkto žaidimo langą per visą kitą ekraną – tą HDMI išėjimą, kuris eina į stream PC capture kortą.
Vienas mygtukas: paleidi, pasirenki žaidimą, spaudi **Start**.

- Capture: **Windows Graphics Capture** (tas pats API kaip OBS „Window Capture (Windows 10+)“). Jokio DLL hook, todėl anti-cheat'ams nekliūva.
- Output: D3D11 flip-model swapchain ant pasirinkto monitoriaus. Kadras visą laiką lieka GPU, nėra kompozitoriaus, encode'o ar CPU kopijų.
- Išvesties langas yra borderless, topmost, niekada neperima fokuso ir nerodo kursoriaus. Jei santykiai skiriasi, aplink pridedamos juodos juostos.
- Startuojant nustatomas aukštas CPU ir realtime GPU scheduling prioritetas (kaip OBS admin režime), kad capture nestrigtų, kai žaidimas apkrauna GPU 100 %.
- Prisimena paskutinį žaidimą (★) ir išvesties monitorių: `%APPDATA%\GameProjector\config.json`.

## Kaip naudoti

1. Prijunk antrą GPU išėjimą prie capture kortos. Windows ekranų nustatymuose jis turi būti **Extend**, ne Duplicate. Rezoliucija ir Hz turi atitikti kortos įvestį, pvz. 1920×1080 @ 60.
2. Paleisk žaidimą **Borderless / Windowed fullscreen** režimu. Su exclusive fullscreen WGC kartais duoda juodą vaizdą.
3. Paleisk `game-projector.exe` (pareikalaus administratoriaus teisių), pasirink išvestį ir žaidimą, spausk **Start** arba dukart spustelk žaidimą.
4. Stream PC OBS'e capture korta tiesiog rodo švarų žaidimo vaizdą.

Projektorius pats sustoja, kai užsidaro žaidimo langas. Tada gali pasirinkti kitą žaidimą.

## Twitch alert'ai

Follow, sub, resub, gift, bits, raid ir channel points įvykiai rodomi kaip banneris ekrano viršuje, tiesiai ant capture kortos išvesties. Stream PC jį gauna jau įkeptą į vaizdą, todėl browser source nereikia. Įvykiai gaunami per **EventSub WebSocket**, serverio nereikia.

Vienkartinis nustatymas:
1. Eik į [dev.twitch.tv/console/apps](https://dev.twitch.tv/console/apps) ir spausk **Register Your Application**.
   - OAuth Redirect URL: `http://localhost` (laukas privalomas, bet nenaudojamas).
   - Category: *Broadcaster Suite*.
   - **Client Type: Public**.
2. Nukopijuok **Client ID** į programos Twitch sekciją ir spausk **Prisijungti su Twitch**.
3. Naršyklėje atsidarys Twitch su kodu. Patvirtink. Programa prisijungs ir pradės klausytis įvykių.

Toliau programa prisijungia pati. Tokenai saugomi `%APPDATA%\GameProjector\twitch.dat`, užšifruoti per Windows DPAPI, ir automatiškai atnaujinami (refresh). **Bandomasis alert'as** mygtukas leidžia pasitikrinti vaizdą be tikro follow.

Alert'ų tekstai (dabar angliški) yra vienoje vietoje: `src/alerts.rs` → `from_event`. Spalvos – `Kind::color`, išvaizda ir animacija – `src/overlay.rs`.

## Įdiegimas ir atnaujinimai

Kiekvienas push'as į `main` GitHub'e sukompiliuoja exe ir išleidžia jį kaip release'ą `build-<nr>` (`.github/workflows/build.yml`). Įdiegta programa pati tikrina release'us (paleidžiant ir kas 6 val.), parsisiunčia naują exe, patikrina jo SHA-256 ir pakeičia save. Persikrauna tada, kai projektorius neveikia ir langas paslėptas tray'uje. Atidarytame lange yra mygtukas **Perkrauti dabar**. Failų kilnoti nebereikia.

Pirmas įdiegimas Windows'e (PowerShell):

```powershell
irm https://raw.githubusercontent.com/GediminasMark/Game-Projector/main/install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -Repo GediminasMark/Game-Projector
```

Programa įdiegiama į `%LOCALAPPDATA%\Programs\GameProjector` ir atsiranda Start meniu. Nustatymuose įjunk **Paleisti kartu su Windows**.

**Privatus repo:** reikia fine-grained token'o su *Contents: read* teise tam repo. Perduok jį `install.ps1 -Token <token>` (įrašomas į programos config'ą) arba įrašyk nustatymuose (*Nustatymai → GitHub token*). Atsisiunčiant `install.ps1` iš privataus repo, reikės to paties token'o arba nukopijuoti failą ranka.

Atnaujinimai veikia tik CI build'uose (juose įkeptas `GP_REPO` ir `GP_BUILD`). Vietinis `cargo build` niekada savęs nekeičia.

## Build

Reikia Rust (MSVC toolchain) ir Windows 10 1903+ (geriausia Windows 11, nes tik ten pavyksta išjungti geltoną capture rėmelį).

```powershell
.\build.ps1          # cargo build --release ir exe nukopijuoja į dist\
.\dist\game-projector.exe
```

Arba be Rust ant Windows: push'ink į GitHub, ir `.github/workflows/build.yml` sukompiliuos `game-projector.exe` (Releases arba Actions → artifact).
Iš macOS/Linux tipų patikra: `scripts/check-windows.sh`.

`cargo run` iš ne-admin terminalo nepasileis (error 740, „requires elevation“), nes manifest'as reikalauja admin teisių. Paleisk exe tiesiogiai arba terminalą kaip administratorių. Jei admin nereikia, `build.rs` pakeisk `requireAdministrator` į `asInvoker`. Tada viskas veiks, tik be GPU prioriteto.

## Struktūra

| Failas | Kas |
|---|---|
| `src/ui.rs` | egui valdymo langas: monitorius, žaidimų sąrašas, Start/Stop, statusas |
| `src/projector.rs` | Atskira gija: WGC capture → savo tekstūra → fullscreen trikampis → Present(vsync) |
| `src/sys.rs` | Win32: langų ir monitorių sąrašai, proceso / GPU prioritetas, DPAPI, naršyklė |
| `src/config.rs` | Prisimenami pasirinkimai |
| `src/update.rs` | Savaiminis atnaujinimas iš GitHub Releases (SHA-256 patikra, exe keitimas, persikrovimas) |
| `src/twitch.rs` | Device Code prisijungimas, token refresh, EventSub WebSocket (keepalive, reconnect) |
| `src/alerts.rs` | EventSub įvykis → alert'o tekstas; eilė |
| `src/overlay.rs` | Direct2D/DirectWrite banneris ant output swapchain'o |
| `build.rs` | Manifest'as: admin + PerMonitorV2 DPI |

## Žinomi apribojimai

- **HDR** žaidimai rodomi SDR formatu (BGRA8), todėl spalvos gali atrodyti išblukusios. Reikės FP16 capture ir tone-map'o.
- Fiksuotas vienas output monitorius. Pakeitus Windows ekranų išdėstymą, reikia Stop ir Start.
- Jei kompiuteryje du GPU, žaidimas, capture ir output turi būti ant to paties adapterio.

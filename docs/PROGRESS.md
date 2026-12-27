# Game Projector – tikslai, kas padaryta, kas liko

> Atnaujinta 2026-12-28. Šį failą atnaujink kartu su kiekvienu reikšmingu pakeitimu (tame pačiame commit'e).
> Techninės detalės agentams yra [`CLAUDE.md`](../CLAUDE.md), naudojimas – [`README.md`](../README.md).

## 1. Kam tai

Dual-PC stream setup'as Windows'e. Ant gaming PC žaidžiama, o antras GPU išėjimas per HDMI eina į **capture kortą** stream PC. Game Projector paima pasirinkto žaidimo langą ir rodo jį per visą tą išėjimą, todėl stream PC OBS'e tereikia capture kortos šaltinio.

## 2. Tikslai (prioriteto tvarka)

1. **Vienas mygtukas.** Paleidi, pasirenki žaidimą, Start. Kitą kartą žaidimas jau pasirinktas.
2. **Nekenkia žaidimui.** Kadras visą laiką lieka GPU, nėra encode'o ir CPU kopijų, aukštas GPU prioritetas kaip OBS.
3. **Neperima fokuso** iš žaidimo ir **neliečia žaidimo proceso**: jokio DLL hook'o, kad anti-cheat nekliūtų.
4. **Mažas ir lengvas:** Rust, be Electron ir be naršyklės variklio.
5. **Twitch alert'ai** (follow, sub/resub/gift, bits, raid, channel points) piešiami tiesiai ant išvesties, be Streamlabs ir browser source.
6. **Atnaujinimai be failų kilnojimo:** push į GitHub, ir Windows'e programa atsinaujina pati.

## 3. Pagrindiniai sprendimai ir kodėl

| Sprendimas | Kodėl | Atmesta |
|---|---|---|
| Windows Graphics Capture (WGC) | Oficialus API, tą patį naudoja OBS, anti-cheat'ai jo neblokuoja | Game hook (DLL injection) – ban rizika. DXGI Duplication – tik visas monitorius |
| Išvestis per HDMI į capture kortą | Mažiausias latency, stream PC nieko nereikia diegti | Tinklas (NVENC + SRT/NDI) – 30–80 ms ir encode |
| D3D11 flip-model swapchain, savas Win32 langas | Tiesus GPU kelias, pilna kontrolė (topmost, no-activate) | wgpu – papildomas sluoksnis be naudos |
| egui (glow) valdymo langas | Mažas, greitas, tas pats Rust | Electron/WebView |
| Alert'ai per Direct2D ant to paties swapchain'o | Žiūrovai mato alert'ą, OBS'e nieko daryti nereikia | Browser source stream PC |
| Twitch EventSub WebSocket + Device Code prisijungimas | Nereikia serverio ir redirect'o, tinka desktop programai | Webhook'ai (reikia viešo serverio), PubSub (išjungtas) |
| Tokenai užšifruoti DPAPI | Gali perskaityti tik tas pats Windows vartotojas | Plain JSON |
| Savaiminis atnaujinimas per GitHub Releases | Push → CI → release → programa atsinaujina pati | Google Drive „Sync“ aplankas (buvo naudotas, nebereikia) |
| Admin manifest'as | Realtime GPU prioritetas be strigimų (kaip OBS) | `asInvoker` – lieka galimybė, jei UAC trukdo |

## 4. Kas padaryta

### 2026-10-14 – pirma versija
- Valdymo langas: išvesties monitoriaus pasirinkimas, žaidimų sąrašas su paieška ir ★ paskutiniu žaidimu, Start/Stop, statusas ir fps.
- Projektorius: WGC window capture → sava tekstūra → letterbox → fullscreen ant išvesties. Langas topmost ir be fokuso, programa prisimena pasirinkimus.
- Twitch alert'ai: Device Code prisijungimas, DPAPI, EventSub (7 įvykių tipai), reconnect, banneris su animacija ir eile, bandomasis alert'as.

### 2026-10-14…19 – pirmo paleidimo darbai (dar netestuota Windows)
- **Auto capture režimas:** jei žaidimas užima visą monitorių, imamas monitoriaus capture (patikimiau fullscreen žaidimams).
- **Automatinis prisijungimas iš naujo** prie žaidimo pagal exe: užsidarius žaidimui, išvestis tampa juoda, o žaidimui grįžus vaizdas grįžta pats.
- **HDR → SDR:** FP16 capture, tone-map, sRGB.
- **Diagnostika:** fps, numesti kadrai per sekundę, capture → draw latency.
- **Crop ir scaling** režimai (Fit / Fill / Stretch / Integer), išskirti į `layout.rs` su testais.
- **Tray** ir **paleidimas kartu su Windows** (scheduled task su aukščiausiomis teisėmis, `--tray`).
- **Mac build'as:** `scripts/build-windows.sh` per cargo-xwin.
- Atskirai `firmware/`: ESP32 „key presser“ (USB ir BLE klaviatūros variantai). Su projektoriaus programa nesusiję.

### 2026-12-27 – atnaujinimai iš GitHub
- `.github/workflows/build.yml`: fmt, clippy `-D warnings`, testai, release build. **Kiekvienas push'as į `main` išleidžia release'ą `build-<nr>`.**
- `src/update.rs`: tikrina paleidžiant ir kas 6 val., parsisiunčia naują exe, patikrina dydį, SHA-256 ir MZ antraštę, pakeičia exe ir persikrauna, kai projektorius neveikia ir langas tray'uje. Nepavykus – rollback.
- Nustatymuose: versija, „Atnaujinti automatiškai“, „Tikrinti dabar“, „Perkrauti dabar“, token privačiam repo.
- `install.ps1`: pirmas įdiegimas iš naujausio release'o, Start meniu nuoroda.
- Projektas perkeltas iš `GameCapture` į `Game-Projector` su git istorija.

### 2026-12-28 – GitHub repo
- Sukurtas viešas repo [`GediminasMark/Game-Projector`](https://github.com/GediminasMark/Game-Projector). Pirmas CI praėjo, išleistas `build-1`.
- `firmware/*/build/` išimtas iš git ir įtrauktas į `.gitignore` (failai lieka tik diske; senoje istorijoje jie tebėra).

## 5. Kas patikrinta ir kas ne

| Patikrinta | Nepatikrinta |
|---|---|
| Kompiliuojasi ir praeina clippy `x86_64-pc-windows-msvc` (tipų patikra iš Linux/Mac) | **Programa dar nė karto nepaleista tikrame Windows** |
| `alerts.rs` ir `layout.rs` unit testai | Twitch prisijungimas su tikru Client ID ir tikri įvykiai |
| Clippy praeina su CI kintamaisiais (`GP_REPO`, `GP_BUILD`) ir be jų | `install.ps1` tikrame Windows |
| GitHub Actions: fmt, clippy, testai, release build ir `build-1` publikavimas (`windows-latest`) | |
| | Savaiminis atnaujinimas (parsisiuntimas, exe keitimas, persikrovimas) |
| | HDR, Auto režimas, tray ir autostart su tikrais žaidimais |

## 6. Kas liko (eilės tvarka)

1. ~~Sukurti GitHub repo ir push'inti~~ – padaryta 2026-12-28, CI žalias, `build-1` išleistas.
2. **Įdiegti Windows'e** per `install.ps1` ir **pirmas tikras paleidimas.** Patikrinti: žaidimų sąrašą, ar išvestis atsiranda tinkamame monitoriuje tinkamu dydžiu, fps, ar neperima fokuso, bandomąjį alert'ą, tray ir autostart.
3. **Patikrinti atnaujinimą:** padaryti nedidelį pakeitimą → push → `build-2` → programa turi atsinaujinti pati.
4. **Twitch:** užregistruoti Public app'ą dev.twitch.tv ir pirmą kartą prisijungti.
5. **Smart App Control** blokuoja nepasirašytą exe. Galimybės: išjungti SAC arba pasirašyti per Azure Artifact Signing (galima įdėti į CI).
6. Žinomi trūkumai: pasikeitus monitorių išdėstymui reikia Stop/Start, hybrid-GPU laptop'uose capture ir output turi būti tame pačiame adapteryje.

## 7. Atviri klausimai savininkui

- **Twitch:** palikti tik alert'us ant išvesties, ar pridėti **in-game overlay** savininkui (žiūrovų skaičius, chat'as per `channel.chat.message` ir įvykiai)? Tai būtų click-through topmost langas žaidimo monitoriuje su `WDA_EXCLUDEFROMCAPTURE`, be DLL injection. O gal Twitch visai išimti?
- **Alert'ų kalba:** dabar angliška (`alerts.rs::from_event`).

## 8. Taisyklės agentams (trumpai)

- Pristatyti pakeitimą savininkui = **commit + push į `main`**. CI turi likti žalias, nes kiekvienas `main` build'as iškart keliauja į savininko PC.
- Prieš push'inant: `cargo fmt`, clippy Windows target'ui (`scripts/check-windows.sh` iš Mac/Linux), testai.
- Jokio `unwrap`/`expect` vietose, kurios runtime gali nepavykti. Kadrai visada lieka GPU. Jokių sunkių priklausomybių (tokio, naršyklės variklio).
- Atnaujink šį failą (4–7 skyrius) tame pačiame commit'e.

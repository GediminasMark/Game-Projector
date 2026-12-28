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
5. **Atnaujinimai be failų kilnojimo:** push į GitHub, ir Windows'e programa atsinaujina pati.

## 3. Pagrindiniai sprendimai ir kodėl

| Sprendimas | Kodėl | Atmesta |
|---|---|---|
| Windows Graphics Capture (WGC) | Oficialus API, tą patį naudoja OBS, anti-cheat'ai jo neblokuoja | Game hook (DLL injection) – ban rizika. DXGI Duplication – tik visas monitorius |
| Išvestis per HDMI į capture kortą | Mažiausias latency, stream PC nieko nereikia diegti | Tinklas (NVENC + SRT/NDI) – 30–80 ms ir encode |
| D3D11 flip-model swapchain, savas Win32 langas | Tiesus GPU kelias, pilna kontrolė (topmost, no-activate) | wgpu – papildomas sluoksnis be naudos |
| egui (glow) valdymo langas | Mažas, greitas, tas pats Rust | Electron/WebView |
| Be Twitch alert'ų (išimta 2026-12-28) | Alert'ai jau eina per OBS stream PC, čia jie dubliuotųsi | Direct2D baneriai + EventSub (kodas commit'e `72023ac`) |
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
- **Programos ikona** (du ekranai, priekiniame žaidimų pultelis; savininko pasirinkta iš 4, `assets/`, piešia `scripts/make-icon.py`): exe, langas, tray.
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
- Valdymo lango peržiūra Mac'e (`cargo run`, `src/preview/`): tikras langas su išgalvotais žaidimais ir monitoriais, be vaizdo fiksavimo ir be nustatymų išsaugojimo. Bendri tipai iškelti į `src/shared.rs`.
- **Twitch alert'ai išimti** (`twitch.rs`, `alerts.rs`, `overlay.rs`, DPAPI, Direct2D, `tungstenite`): savininkas alert'us rodo per OBS stream PC.
- Žaidimų sąrašo tekstas sulygiuotas kairėje.
- **Langelis virš žaidimo** (`src/hud.rs`, nustatymuose, numatytai išjungtas): LIVE ir žiūrovų skaičius, kas chat'e, fps ir vėlavimas, Twitch chat'o žinutės (numatytai 20 s) su animacijomis. Atskiras langas, į žaidimą nesikiša, nuo fiksavimo neslepiamas. Kai įjungtas, Auto fiksuoja tik žaidimo langą.
- **Twitch** grįžo tik langeliui: chat'as (EventSub), žiūrovai ir chat'o dalyviai (Helix kas 30 s). Follow, sub, gift, bits, raid ir channel points matosi langelyje kaip mažos spalvotos kortelės (tik savininkui, žiūrovams alert'us rodo OBS).

## 5. Kas patikrinta ir kas ne

| Patikrinta | Nepatikrinta |
|---|---|
| **Tikrame Windows su Apex fullscreen (savininkas, 2026-12-28, `build-7`):** vaizdas stream PC, langelis virš žaidimo matosi ir į streamą nepatenka, žaidimas nesulėtėjo, Twitch prisijungimas | Kiekvienas Twitch įvykių tipas atskirai (sub, gift, bits, raid, channel points) |
| Savaiminis atnaujinimas iš GitHub | HDR žaidimai |
| Unit testai (`layout`, `cards`, `chat`), clippy, CI ir release'ai | Tray ir paleidimas kartu su Windows |
| Langelio išvaizda (CI artifact `hud-preview`) | Kiti žaidimai, monitoriaus fiksavimas (Auto be langelio) |

## 6. Kas liko (eilės tvarka)

1. Stebėti, ar kas nesugenda per tikrus streamus.
2. **Smart App Control** gali blokuoti nepasirašytą exe. Galimybės: išjungti SAC arba pasirašyti per Azure Artifact Signing (galima įdėti į CI).
3. Žinomi trūkumai: pasikeitus monitorių išdėstymui reikia Stop/Start, hybrid-GPU laptop'uose capture ir output turi būti tame pačiame adapteryje.
4. **Suderinamumas su „Smooth“** (github.com/fursonek/smooth, pakeičia užduočių juostą ir Alt+Tab, veikia be admin teisių). `src/tray.rs` dabar praleidžia jos `TaskbarCreated` ir ikonos paspaudimus (tikrame Windows netikrinta). Kai priekyje mūsų langas (admin), Windows neduoda jai klavišų, todėl jos Alt+Tab ten neveikia. Jos 0.6 minimizuoja exclusive fullscreen žaidimus (jų issue 902), o minimizuotas langas neduoda kadrų: `projector.rs` dabar tai parašo būsenoje ir kas sekundę iškelia išvesties langą virš kitų topmost langų (Smooth juosta laiko save virš jo). Savininko atvejis (su Smooth vaizdas nepasiekia stream PC) dar nepatvirtintas: laukiama, ką rodo būsena ir fps.

## 7. Atviri klausimai savininkui

- Ką toliau: žaidimo garsas į HDMI, privatumo ekranas, OBS valdymas ir būsena langelyje?

## 8. Taisyklės agentams (trumpai)

- Pristatyti pakeitimą savininkui = **commit + push į `main`**. CI turi likti žalias, nes kiekvienas `main` build'as iškart keliauja į savininko PC.
- Prieš push'inant: `cargo fmt`, clippy Windows target'ui (`scripts/check-windows.sh` iš Mac/Linux), testai.
- Jokio `unwrap`/`expect` vietose, kurios runtime gali nepavykti. Kadrai visada lieka GPU. Jokių sunkių priklausomybių (tokio, naršyklės variklio).
- Atnaujink šį failą (4–7 skyrius) tame pačiame commit'e.

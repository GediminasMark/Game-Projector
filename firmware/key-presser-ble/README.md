# Key Presser – Bluetooth (paprastas ESP32, WiFi+BT)

Paprastas ESP32 neturi tikro USB, todėl jis prisistato kaip **Bluetooth klaviatūra** ir
nurodytu intervalu spaudžia **F**. USB kabelis reikalingas tik maitinimui, įrašymui ir
komandoms (COM prievadas).

## Įrašymas (Arduino IDE 2)
1. File → Preferences → *Additional boards manager URLs*:
   `https://espressif.github.io/arduino-esp32/package_esp32_index.json`
2. Tools → Board → Boards Manager → įdiek **esp32 by Espressif** (3.x).
3. Atidaryk `key-presser-ble.ino`.
4. Tools → Board: **ESP32 Dev Module**, Port: plokštės COM prievadas.
5. Upload. Jei rašo „Connecting…“ ir nepavyksta – tuo metu palaikyk **BOOT** mygtuką.
   Jei Windows nemato COM prievado, įdiek USB tvarkyklę (CP210x arba CH340 – priklauso nuo lusto ant plokštės).

## Suporavimas (vieną kartą)
Windows: Settings → Bluetooth & devices → **Add device** → Bluetooth → **Key Presser**.
Kol nesuporuota, mėlynas LED mirksi.

## Naudojimas
- Prisijungus plokštė **nieko nespaudžia**.
- **BOOT** mygtukas: įjungti / išjungti. Mėlynas LED dega, kol spaudžia.
- Numatyta: F kas 1000 ms ±15 %, laikoma 30–70 ms.

## Komandos (Serial Monitor, 115200, „Newline“)
| Komanda | Ką daro |
|---|---|
| `ON` / `OFF` | įjungti / išjungti |
| `INT 1000` | intervalas ms |
| `JIT 15` | atsitiktinis svyravimas ±% |
| `HOLD 30 70` | kiek ms laikomas klavišas (min max) |
| `KEY f` | klavišas: a–z, 0–9 arba tarpas |
| `PRESS` | vienas paspaudimas dabar |
| `STATUS` | rodo nustatymus ir ar prisijungta |

Nustatymai po išjungimo grįžta į numatytuosius (juos keisk failo viršuje).

# Key Presser (Seeed XIAO ESP32S3 / ESP32-S2 / ESP32-S3)

Plokštė prisistato kaip tikra USB klaviatūra ir **vos gavusi maitinimą** spaudžia **F**
kas 10–20 s (atsitiktinai), klavišą laikydama 30–70 ms.
Tuo pačiu kabeliu ji yra ir COM prievadas komandoms.

## Naudojimas
- Įjungus maitinimą plokštė iškart pradeda spausti (pirmas paspaudimas po 10–20 s).
- **B** (BOOT) mygtukas: pristabdyti / tęsti. Oranžinis LED dega, kol spaudžia.
- F eina į **aktyvų langą**: kol plokštė prijungta, žaidimas turi būti aktyvus.

## Įrašymas (Arduino IDE 2 arba arduino-cli)
1. Įdiek **esp32 by Espressif** (3.x) per Boards Manager
   (URL: `https://espressif.github.io/arduino-esp32/package_esp32_index.json`).
2. Tools: Board **XIAO_ESP32S3** (arba ESP32S3/ESP32S2 Dev Module),
   USB Mode **USB-OTG (TinyUSB)**, USB CDC On Boot **Enabled**.
3. Įjunk įrašymo režimą: laikyk **B**, spustelk **R** (arba įkišk kabelį), paleisk **B**.
4. Upload. Po įrašymo spustelk **R**.

arduino-cli:
```
arduino-cli upload --fqbn "esp32:esp32:XIAO_ESP32S3:USBMode=default,CDCOnBoot=default" -p <port> .
```

## Komandos (Serial Monitor, 115200, „Newline“)
| Komanda | Ką daro |
|---|---|
| `ON` / `OFF` | tęsti / pristabdyti (iki kito įjungimo) |
| `INT 10000 20000` | atsitiktinis intervalas ms (min max) |
| `HOLD 30 70` | kiek ms laikomas klavišas (min max) |
| `KEY f` | kuris klavišas |
| `PRESS` | vienas paspaudimas dabar |
| `STATUS` | rodo nustatymus |

Po išjungimo grįžta numatytieji nustatymai (juos keisk failo viršuje).

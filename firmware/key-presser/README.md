# Key Presser (Seeed XIAO ESP32S3 / ESP32-S2 / ESP32-S3)

The board shows up as a real USB keyboard and, **as soon as it has power**, presses **F**
every 10–20 s (at random), holding the key for 30–70 ms.
Over the same cable it is also a COM port for commands.

## Use
- The board starts pressing as soon as it is powered (the first press comes after 10–20 s).
- **B** (BOOT) button: pause / resume. The orange LED is lit while it is pressing.
- F goes to the **active window**: while the board is connected, the game has to be active.

## Flashing (Arduino IDE 2 or arduino-cli)
1. Install **esp32 by Espressif** (3.x) in the Boards Manager
   (URL: `https://espressif.github.io/arduino-esp32/package_esp32_index.json`).
2. Tools: Board **XIAO_ESP32S3** (or ESP32S3/ESP32S2 Dev Module),
   USB Mode **USB-OTG (TinyUSB)**, USB CDC On Boot **Enabled**.
3. Enter flashing mode: hold **B**, tap **R** (or plug in the cable), release **B**.
4. Upload. Tap **R** afterwards.

arduino-cli:
```
arduino-cli upload --fqbn "esp32:esp32:XIAO_ESP32S3:USBMode=default,CDCOnBoot=default" -p <port> .
```

## Commands (Serial Monitor, 115200, "Newline")
| Command | What it does |
|---|---|
| `ON` / `OFF` | resume / pause (until the next power-on) |
| `INT 10000 20000` | random interval in ms (min max) |
| `HOLD 30 70` | how long the key is held, in ms (min max) |
| `KEY f` | which key |
| `PRESS` | one press now |
| `STATUS` | shows the settings |

Settings return to the defaults after power-off (change those at the top of the file).

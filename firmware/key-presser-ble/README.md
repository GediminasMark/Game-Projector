# Key Presser – Bluetooth (plain ESP32, WiFi+BT)

The plain ESP32 has no native USB, so it shows up as a **Bluetooth keyboard** and
presses **F** at a set interval. The USB cable is only for power, flashing and
commands (COM port).

## Flashing (Arduino IDE 2)
1. File → Preferences → *Additional boards manager URLs*:
   `https://espressif.github.io/arduino-esp32/package_esp32_index.json`
2. Tools → Board → Boards Manager → install **esp32 by Espressif** (3.x).
3. Open `key-presser-ble.ino`.
4. Tools → Board: **ESP32 Dev Module**, Port: the board's COM port.
5. Upload. If it says "Connecting…" and fails, hold the **BOOT** button meanwhile.
   If Windows doesn't see a COM port, install the USB driver (CP210x or CH340, depending on the chip on the board).

## Pairing (once)
Windows: Settings → Bluetooth & devices → **Add device** → Bluetooth → **Key Presser**.
The blue LED blinks until it is paired.

## Use
- Once connected, the board **presses nothing**.
- **BOOT** button: turn on / off. The blue LED is lit while it is pressing.
- Default: F every 1000 ms ±15 %, held for 30–70 ms.

## Commands (Serial Monitor, 115200, "Newline")
| Command | What it does |
|---|---|
| `ON` / `OFF` | turn on / off |
| `INT 1000` | interval in ms |
| `JIT 15` | random variation in ±% |
| `HOLD 30 70` | how long the key is held, in ms (min max) |
| `KEY f` | key: a–z, 0–9 or space |
| `PRESS` | one press now |
| `STATUS` | shows the settings and whether it is connected |

Settings return to the defaults after power-off (change those at the top of the file).

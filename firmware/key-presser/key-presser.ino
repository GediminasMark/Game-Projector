// Key Presser: an ESP32-S2/S3 that is a real USB keyboard and presses F at a random interval
// (10-20 s by default).
//
// It starts pressing as soon as it gets power; the BOOT button pauses/resumes. The LED is on while running, off while stopped (RGB LED: green; Seeed XIAO
// ESP32S3: the orange user LED).
//
// The same USB cable is also a serial port (COM) for commands, one per line (115200 baud, any
// terminal or later Game Projector):
//   ON | OFF            start / stop
//   INT <min> <max>     random interval between presses, ms, e.g. INT 10000 20000
//   HOLD <min> <max>    how long the key stays down, ms, e.g. HOLD 30 70
//   KEY <char>          which key, e.g. KEY f
//   PRESS               one press now
//   STATUS              print the settings
//
// Arduino IDE (esp32 core 3.x): Board "XIAO_ESP32S3", "ESP32S3 Dev Module" or "ESP32S2 Dev Module",
// Tools > USB Mode: "USB-OTG (TinyUSB)", Tools > USB CDC On Boot: "Enabled".

#include "USB.h"
#include "USBHIDKeyboard.h"

USBHIDKeyboard Keyboard;

// Defaults (changeable over serial; not saved across power-off).
static uint32_t intervalMinMs = 10000;
static uint32_t intervalMaxMs = 20000;
static uint16_t holdMinMs = 30;
static uint16_t holdMaxMs = 70;
static char key = 'f';

static const int BUTTON = 0;  // BOOT button on S2/S3 dev boards
static bool running = true;
static uint32_t nextAt = 0;
static String line;

static void led(bool on) {
#if defined(RGB_BUILTIN)
  rgbLedWrite(RGB_BUILTIN, 0, on ? 40 : 0, 0);
#elif defined(ARDUINO_XIAO_ESP32S3)
  digitalWrite(LED_BUILTIN, on ? LOW : HIGH);  // active low
#elif defined(LED_BUILTIN)
  digitalWrite(LED_BUILTIN, on ? HIGH : LOW);
#endif
}

static uint32_t nextDelay() {
  return random(intervalMinMs, intervalMaxMs + 1);
}

static void pressOnce() {
  Keyboard.press(key);
  delay(random(holdMinMs, holdMaxMs + 1));
  Keyboard.release(key);
}

static void setRunning(bool on) {
  running = on;
  nextAt = millis() + nextDelay();
  led(on);
  Serial.println(on ? "ON" : "OFF");
}

static void status() {
  Serial.printf("%s key=%c int=%lu-%lums hold=%u-%ums\n", running ? "ON" : "OFF", key, (unsigned long)intervalMinMs,
                (unsigned long)intervalMaxMs, holdMinMs, holdMaxMs);
}

static void command(String c) {
  c.trim();
  String up = c;
  up.toUpperCase();
  if (up == "ON") {
    setRunning(true);
  } else if (up == "OFF") {
    setRunning(false);
  } else if (up.startsWith("INT ")) {
    int sp = c.indexOf(' ', 4);
    long a = c.substring(4, sp < 0 ? c.length() : sp).toInt();
    long b = sp < 0 ? a : c.substring(sp + 1).toInt();
    if (a >= 20 && b >= a) {
      intervalMinMs = a;
      intervalMaxMs = b;
      nextAt = millis() + nextDelay();
    }
    status();
  } else if (up.startsWith("HOLD ")) {
    int sp = c.indexOf(' ', 5);
    long a = c.substring(5, sp < 0 ? c.length() : sp).toInt();
    long b = sp < 0 ? a : c.substring(sp + 1).toInt();
    if (a >= 5 && b >= a && b <= 1000) {
      holdMinMs = a;
      holdMaxMs = b;
    }
    status();
  } else if (up.startsWith("KEY ") && c.length() >= 5) {
    key = c.charAt(4);
    status();
  } else if (up == "PRESS") {
    pressOnce();
    Serial.println("PRESSED");
  } else if (up == "STATUS") {
    status();
  } else if (c.length() > 0) {
    Serial.println("? ON OFF INT HOLD KEY PRESS STATUS");
  }
}

void setup() {
  pinMode(BUTTON, INPUT_PULLUP);
#if !defined(RGB_BUILTIN) && defined(LED_BUILTIN)
  pinMode(LED_BUILTIN, OUTPUT);
#endif
  Serial.begin(115200);
  Keyboard.begin();
  USB.begin();
  randomSeed(esp_random());
  // Running from power-up; the first press comes after one interval.
  nextAt = millis() + nextDelay();
  led(running);
}

void loop() {
  // BOOT button toggles (debounced, on release).
  static bool wasDown = false;
  static uint32_t downAt = 0;
  bool down = digitalRead(BUTTON) == LOW;
  if (down && !wasDown) downAt = millis();
  if (!down && wasDown && millis() - downAt > 30) setRunning(!running);
  wasDown = down;

  while (Serial.available()) {
    char ch = Serial.read();
    if (ch == '\n' || ch == '\r') {
      command(line);
      line = "";
    } else if (line.length() < 64) {
      line += ch;
    }
  }

  if (running && (int32_t)(millis() - nextAt) >= 0) {
    pressOnce();
    nextAt = millis() + nextDelay();
  }
  delay(1);
}

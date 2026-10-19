// Key Presser (Bluetooth): a classic ESP32 (WiFi+BT, no native USB) that is a Bluetooth keyboard
// and presses F at an interval. Pair it once in Windows: Settings > Bluetooth & devices >
// Add device > Bluetooth > "Key Presser".
//
// The BOOT button starts/stops it (it starts STOPPED, so connecting never types into the wrong
// window). The blue LED (GPIO2 on most dev boards) blinks while waiting for Bluetooth, is on while
// pressing, off while connected and stopped.
//
// The board's USB cable is a serial port (COM) for commands, one per line (115200 baud):
//   ON | OFF            start / stop
//   INT <ms>            interval between presses, e.g. INT 1000
//   JIT <percent>       random +/- variation of the interval, e.g. JIT 15
//   HOLD <min> <max>    how long the key stays down, ms, e.g. HOLD 30 70
//   KEY <char>          which key: a-z, 0-9 or space, e.g. KEY f
//   PRESS               one press now
//   STATUS              print the settings
//
// Arduino IDE (esp32 core 3.x): Board "ESP32 Dev Module".

#include <BLEDevice.h>
#include <BLEHIDDevice.h>
#include <BLEServer.h>
#include <HIDTypes.h>

// Defaults (changeable over serial; not saved across power-off).
static uint32_t intervalMs = 1000;
static uint8_t jitterPct = 15;
static uint16_t holdMinMs = 30;
static uint16_t holdMaxMs = 70;
static char key = 'f';

static const int BUTTON = 0;  // BOOT button
#ifdef LED_BUILTIN
static const int LED = LED_BUILTIN;
#else
static const int LED = 2;
#endif

static bool running = false;
static uint32_t nextAt = 0;
static String line;

static BLEHIDDevice *hid;
static BLECharacteristic *input;
static volatile bool connected = false;

// Standard boot keyboard, report ID 1: modifiers, reserved, 6 keys; LED output report.
static const uint8_t REPORT_MAP[] = {
  USAGE_PAGE(1), 0x01,        // Generic Desktop
  USAGE(1), 0x06,             // Keyboard
  COLLECTION(1), 0x01,        // Application
  REPORT_ID(1), 0x01,
  USAGE_PAGE(1), 0x07,        // Key codes
  USAGE_MINIMUM(1), 0xE0,
  USAGE_MAXIMUM(1), 0xE7,
  LOGICAL_MINIMUM(1), 0x00,
  LOGICAL_MAXIMUM(1), 0x01,
  REPORT_SIZE(1), 0x01,
  REPORT_COUNT(1), 0x08,
  HIDINPUT(1), 0x02,          // Modifiers
  REPORT_COUNT(1), 0x01,
  REPORT_SIZE(1), 0x08,
  HIDINPUT(1), 0x01,          // Reserved
  REPORT_COUNT(1), 0x05,
  REPORT_SIZE(1), 0x01,
  USAGE_PAGE(1), 0x08,        // LEDs
  USAGE_MINIMUM(1), 0x01,
  USAGE_MAXIMUM(1), 0x05,
  HIDOUTPUT(1), 0x02,
  REPORT_COUNT(1), 0x01,
  REPORT_SIZE(1), 0x03,
  HIDOUTPUT(1), 0x01,         // LED padding
  REPORT_COUNT(1), 0x06,
  REPORT_SIZE(1), 0x08,
  LOGICAL_MINIMUM(1), 0x00,
  LOGICAL_MAXIMUM(1), 0x65,
  USAGE_PAGE(1), 0x07,
  USAGE_MINIMUM(1), 0x00,
  USAGE_MAXIMUM(1), 0x65,
  HIDINPUT(1), 0x00,          // Keys
  END_COLLECTION(0)
};

class Callbacks : public BLEServerCallbacks {
  void onConnect(BLEServer *) override {
    connected = true;
    Serial.println("BT connected");
  }
  void onDisconnect(BLEServer *) override {
    connected = false;
    Serial.println("BT disconnected");
    BLEDevice::startAdvertising();
  }
};

// HID usage code for a character (0 if unsupported).
static uint8_t usage(char c) {
  if (c >= 'a' && c <= 'z') return 0x04 + (c - 'a');
  if (c >= 'A' && c <= 'Z') return 0x04 + (c - 'A');
  if (c >= '1' && c <= '9') return 0x1E + (c - '1');
  if (c == '0') return 0x27;
  if (c == ' ') return 0x2C;
  return 0;
}

static void send(uint8_t code) {
  uint8_t report[8] = {0, 0, code, 0, 0, 0, 0, 0};
  input->setValue(report, sizeof(report));
  input->notify();
}

static void pressOnce() {
  if (!connected) return;
  send(usage(key));
  delay(random(holdMinMs, holdMaxMs + 1));
  send(0);
}

static uint32_t nextDelay() {
  int32_t span = (int32_t)intervalMs * jitterPct / 100;
  int32_t d = (int32_t)intervalMs + (span > 0 ? (int32_t)random(-span, span + 1) : 0);
  return d < 20 ? 20 : (uint32_t)d;
}

static void setRunning(bool on) {
  running = on;
  nextAt = millis() + nextDelay();
  Serial.println(on ? "ON" : "OFF");
}

static void status() {
  Serial.printf("%s %s key=%c int=%lums jit=%u%% hold=%u-%ums\n", running ? "ON" : "OFF", connected ? "BT" : "no-BT", key,
                (unsigned long)intervalMs, jitterPct, holdMinMs, holdMaxMs);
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
    long v = c.substring(4).toInt();
    if (v >= 20) intervalMs = v;
    status();
  } else if (up.startsWith("JIT ")) {
    long v = c.substring(4).toInt();
    if (v >= 0 && v <= 90) jitterPct = v;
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
    if (usage(c.charAt(4))) key = c.charAt(4);
    status();
  } else if (up == "PRESS") {
    pressOnce();
    Serial.println(connected ? "PRESSED" : "no BT connection");
  } else if (up == "STATUS") {
    status();
  } else if (c.length() > 0) {
    Serial.println("? ON OFF INT JIT HOLD KEY PRESS STATUS");
  }
}

void setup() {
  pinMode(BUTTON, INPUT_PULLUP);
  pinMode(LED, OUTPUT);
  Serial.begin(115200);
  randomSeed(esp_random());

  BLEDevice::init("Key Presser");
  BLEServer *server = BLEDevice::createServer();
  server->setCallbacks(new Callbacks());
  hid = new BLEHIDDevice(server);
  input = hid->inputReport(1);
  hid->outputReport(1);  // keyboard LEDs (ignored)
  hid->manufacturer("GMark");
  hid->pnp(0x02, 0xE502, 0xA111, 0x0210);
  hid->hidInfo(0x00, 0x01);
  hid->reportMap((uint8_t *)REPORT_MAP, sizeof(REPORT_MAP));
  hid->startServices();

  // Bonded pairing without a PIN (Windows remembers it).
  BLESecurity *security = new BLESecurity();
  security->setAuthenticationMode(true, false, true);

  BLEAdvertising *adv = BLEDevice::getAdvertising();
  adv->setAppearance(HID_KEYBOARD);
  adv->addServiceUUID(hid->hidService()->getUUID());
  adv->start();
  Serial.println("Key Presser: waiting for Bluetooth pairing");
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

  if (running && connected && (int32_t)(millis() - nextAt) >= 0) {
    pressOnce();
    nextAt = millis() + nextDelay();
  }

  // LED: blink while not connected, on while pressing, off otherwise.
  digitalWrite(LED, !connected ? (millis() / 500) % 2 : running);
  delay(1);
}

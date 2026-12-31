// Cateyes' firmware: two magic eye tubes and an LED beside each, driven from two levels, left and
// right, once a tick. The levels come from source(): the brain's sACN frame while one is live,
// dark otherwise. The logic is in drive.h and sacn.h, apart from the pins and the network, and
// the tube's level-to-duty table in tube_duty.h.
//
// The network and the patch are in generated.h, which build.sh writes from clockwork.dot,
// clockwork.qxw and cateyes.qxf before every build.

#include <ESP8266WiFi.h>
#include <WiFiUdp.h>

#include "generated.h"
#include "drive.h"
#include "sacn.h"

// Each tube pin through 10 kΩ to the driver board's audio input.
const uint8_t PIN_TUBE_LEFT = 12;    // D6
const uint8_t PIN_TUBE_RIGHT = 14;   // D5
// Active high.
const uint8_t PIN_LED_LEFT = 4;      // D2
const uint8_t PIN_LED_RIGHT = 5;     // D1
// The ESP-12 module's blue LED, lit when low.
const uint8_t PIN_BLINK = 2;      // D4

// The blue LED: lit steadily while following sACN; without it, a pulse lit this long at the
// start of every period.
const uint32_t BLINK_PERIOD_MS = 1000;
const uint32_t BLINK_LIT_MS = 15;
// How brightly it is lit, in PWM_RANGE parts: half. It is lit when low, so the pin's duty is
// the rest of the period.
const uint32_t BLINK_DUTY = cateyes::PWM_RANGE / 2;

// The tick last driven onto the pins.
uint64_t lastTick = 0;

WiFiUDP sacnUdp;
uint8_t sacnBuffer[cateyes::SACN_PACKET_MAX];

// The cateyes' channels from the last frame, and when it arrived. Following while a frame is
// live; dark otherwise.
uint8_t dmx[patch::CHANNELS];
bool following = false;
uint32_t frameAt = 0;
cateyes::SacnFollower follower;
// Whether a second source has been logged since following began, so it is said once.
bool otherSourceSaid = false;

// Fails loudly: says why, and resets. The pins go undriven at the reset and low at setup().
void halt(const char *why) {
  Serial.printf("cateyes: %s; restarting\n", why);
  Serial.flush();
  panic();
}

void stopFollowing(const char *why) {
  if (following) {
    Serial.printf("cateyes: %s, dark\n", why);
  }
  following = false;
  otherSourceSaid = false;
}

void receiveSacn() {
  static bool shortWarned = false;
  while (sacnUdp.parsePacket() > 0) {
    const int len = sacnUdp.read(sacnBuffer, sizeof sacnBuffer);
    if (len <= 0) {
      Serial.printf("cateyes: an sACN datagram announced but not read (%d)\n", len);
      continue;
    }
    switch (follower.take(sacnBuffer, len, patch::SACN_UNIVERSE, patch::DMX_ADDRESS,
                          patch::CHANNELS, dmx)) {
      case cateyes::Sacn::ignored:
        break;
      case cateyes::Sacn::other_source:
        if (!otherSourceSaid) {
          Serial.printf("cateyes: a second sACN source on universe %u, from %s, ignored\n",
                        patch::SACN_UNIVERSE, sacnUdp.remoteIP().toString().c_str());
          otherSourceSaid = true;
        }
        break;
      case cateyes::Sacn::terminated:
        stopFollowing("sACN stream terminated");
        break;
      case cateyes::Sacn::short_frame:
        if (!shortWarned) {
          Serial.printf("cateyes: an sACN frame stops short of DMX %u–%u\n", patch::DMX_ADDRESS,
                        patch::DMX_ADDRESS + patch::CHANNELS - 1);
          shortWarned = true;
        }
        break;
      case cateyes::Sacn::frame:
        if (!following) {
          Serial.printf("cateyes: following sACN\n");
        }
        following = true;
        frameAt = millis();
        break;
    }
  }
  if (following && millis() - frameAt > cateyes::SACN_TIMEOUT_MS) {
    follower.lose();
    stopFollowing("sACN lost");
  }
}

// The seam: the two levels for a tick. Nothing after it knows where they come from.
cateyes::Levels source() {
  if (following) {
    return cateyes::Levels{dmx[patch::EYE_LEFT], dmx[patch::EYE_RIGHT]};
  }
  return cateyes::DARK;
}

// Held for as long as they are to be called: the WiFi stack drops a handler whose handle goes.
WiFiEventHandler onConnected;
WiFiEventHandler onDisconnected;

void setup() {
  // Low before anything else: bars at rest and LEDs off until the first tick. Until here the
  // pins are as the boot ROM leaves them.
  digitalWrite(PIN_TUBE_LEFT, LOW);
  digitalWrite(PIN_TUBE_RIGHT, LOW);
  digitalWrite(PIN_LED_LEFT, LOW);
  digitalWrite(PIN_LED_RIGHT, LOW);
  pinMode(PIN_TUBE_LEFT, OUTPUT);
  pinMode(PIN_TUBE_RIGHT, OUTPUT);
  pinMode(PIN_LED_LEFT, OUTPUT);
  pinMode(PIN_LED_RIGHT, OUTPUT);
  digitalWrite(PIN_BLINK, HIGH);
  pinMode(PIN_BLINK, OUTPUT);

  analogWriteFreq(cateyes::CARRIER_HZ);
  analogWriteRange(cateyes::PWM_RANGE);

  // At 74880, the boot ROM's own rate, so its reset cause and any crash dump read in the same log.
  Serial.begin(74880);
  Serial.println();
  Serial.printf("cateyes: start (%s), joining \"%s\" as %u.%u.%u.%u, sACN universe %u on port "
                "%u, DMX %u–%u, tube table %s\n",
                ESP.getResetReason().c_str(), net::WIFI_SSID, net::ADDRESS[0], net::ADDRESS[1],
                net::ADDRESS[2], net::ADDRESS[3], patch::SACN_UNIVERSE, net::SACN_PORT,
                patch::DMX_ADDRESS, patch::DMX_ADDRESS + patch::CHANNELS - 1,
                cateyes::TUBE_DUTY_MEASURED ? "measured" : "a placeholder, not measured");

  // The address is fixed, from clockwork.dot, and modem sleep is off, so a packet is never held
  // for a beacon interval. Not persisted: the settings come from the build, not flash.
  WiFi.persistent(false);
  onConnected = WiFi.onStationModeConnected([](const WiFiEventStationModeConnected &e) {
    Serial.printf("cateyes: WiFi associated on channel %u\n", e.channel);
  });
  onDisconnected = WiFi.onStationModeDisconnected([](const WiFiEventStationModeDisconnected &e) {
    Serial.printf("cateyes: WiFi disconnected, reason %u\n", e.reason);
  });
  if (!WiFi.mode(WIFI_STA)) {
    halt("the WiFi would not go into station mode");
  }
  if (!WiFi.setSleepMode(WIFI_NONE_SLEEP)) {
    halt("the WiFi would not turn modem sleep off");
  }
  if (!WiFi.setAutoReconnect(true)) {
    halt("the WiFi would not reconnect by itself");
  }
  if (!WiFi.config(IPAddress(net::ADDRESS), IPAddress(net::GATEWAY), IPAddress(net::NETMASK))) {
    halt("the WiFi refused the fixed address");
  }
  if (WiFi.begin(net::WIFI_SSID, net::WIFI_PSK, net::WIFI_CHANNEL) == WL_CONNECT_FAILED) {
    halt("the WiFi refused to start joining");
  }
  if (sacnUdp.begin(net::SACN_PORT) != 1) {
    halt("no socket for sACN");
  }

  lastTick = cateyes::tickAt(micros64());
}

// The PWM is made by a timer interrupt, so it would run on with its last duties if loop() stopped
// being called. It cannot stop without the core's watchdog resetting the chip within seconds, and
// a reset leaves the pins undriven, no carrier, until setup() drives them low again.
void loop() {
  receiveSacn();

  // After the sACN, so the LED shows whether it is followed as of this pass. Every pass, not
  // every tick: the pulse is shorter than a tick. From the 64-bit clock, which does not wrap,
  // where millis() would put a short period in every 49.7 days. Written only when it changes:
  // the loop passes thousands of times a second.
  static bool wasLit = false;
  const bool lit = following || micros64() / 1000 % BLINK_PERIOD_MS < BLINK_LIT_MS;
  if (lit != wasLit) {
    analogWrite(PIN_BLINK, lit ? cateyes::PWM_RANGE - BLINK_DUTY : cateyes::PWM_RANGE);
    wasLit = lit;
  }

  const uint64_t tick = cateyes::tickAt(micros64());
  if (tick == lastTick) {
    return;
  }
  if (tick != lastTick + 1) {
    Serial.printf("cateyes: %llu ticks skipped\n",
                  static_cast<unsigned long long>(tick - lastTick - 1));
  }
  lastTick = tick;

  const cateyes::Duties duties = cateyes::duties(source());
  analogWrite(PIN_TUBE_LEFT, duties.tubeLeft);
  analogWrite(PIN_TUBE_RIGHT, duties.tubeRight);
  analogWrite(PIN_LED_LEFT, duties.ledLeft);
  analogWrite(PIN_LED_RIGHT, duties.ledRight);
}

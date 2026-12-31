// Cateyes' logic, apart from the pins, so it builds and is tested on the host (test/test.cpp):
// the tick, and a level to a duty for a tube and for an LED.

#pragma once

#include <stdint.h>

#include "tube_duty.h"

namespace cateyes {

// Each channel's level: 0 bars at rest, fully open, 255 bars fully closed.
struct Levels {
  uint8_t left;
  uint8_t right;
};

// Each pin's duty, in PWM_RANGE parts of the carrier's period.
struct Duties {
  uint16_t tubeLeft;
  uint16_t tubeRight;
  uint16_t ledLeft;
  uint16_t ledRight;
};

// The project's frame time.
constexpr uint32_t TICK_US = 25000;

// The carrier on every pin. The tube driver's input is AC-coupled and rectified, so a level must
// arrive as the amplitude of something alternating; a steady pin is no signal. The ESP8266 has one
// PWM frequency for all its pins, so the LEDs run at it too.
constexpr uint32_t CARRIER_HZ = 1000;
constexpr uint32_t PWM_RANGE = 10000;
// The tube's response rises with duty to half the period and falls again past it, so a tube pin
// never goes past half.
constexpr uint32_t TUBE_DUTY_MAX = PWM_RANGE / 2;

constexpr bool tubeDutyValid() {
  if (TUBE_DUTY[0] != 0) {
    return false;
  }
  for (int level = 0; level < 256; level++) {
    if (TUBE_DUTY[level] > TUBE_DUTY_MAX) {
      return false;
    }
    if (level > 0 && TUBE_DUTY[level] < TUBE_DUTY[level - 1]) {
      return false;
    }
  }
  return true;
}
static_assert(tubeDutyValid(),
              "TUBE_DUTY must start at 0, never fall, and never pass half the period");

// The tick an elapsed time falls in. Worked out from the time each tick, never counted up, so a
// long run adds no rounding.
inline uint64_t tickAt(uint64_t elapsedUs) {
  return elapsedUs / TICK_US;
}

// What the eyes show with no live frame: both dark, bars at rest and LEDs off.
constexpr Levels DARK = {0, 0};

inline uint16_t tubeDuty(uint8_t level) {
  return TUBE_DUTY[level];
}

// The LEDs take the whole period and no table: brightness in proportion to the level.
inline uint16_t ledDuty(uint8_t level) {
  return static_cast<uint16_t>(static_cast<uint32_t>(level) * PWM_RANGE / 255);
}

inline Duties duties(Levels levels) {
  return Duties{tubeDuty(levels.left), tubeDuty(levels.right), ledDuty(levels.left),
                ledDuty(levels.right)};
}

}  // namespace cateyes

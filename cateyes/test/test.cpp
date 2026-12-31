// Host tests of cateyes' logic, drive.h and sacn.h. Run by test.sh. A failure names the check and
// the values, and exits non-zero.

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "drive.h"
#include "sacn.h"

using namespace cateyes;

static int failures = 0;

#define CHECK(condition, ...)                                        \
  do {                                                               \
    if (!(condition)) {                                              \
      fprintf(stderr, "%s:%d: failed: %s: ", __FILE__, __LINE__,     \
              #condition);                                           \
      fprintf(stderr, __VA_ARGS__);                                  \
      fprintf(stderr, "\n");                                         \
      failures++;                                                    \
    }                                                                \
  } while (0)

// Dark is every pin off: no carrier on the tubes, which is bars at rest, and the LEDs out.
static void testDark() {
  const Duties dark = duties(DARK);
  CHECK(dark.tubeLeft == 0 && dark.tubeRight == 0 && dark.ledLeft == 0 && dark.ledRight == 0,
        "dark: tubes %u %u, LEDs %u %u", dark.tubeLeft, dark.tubeRight, dark.ledLeft,
        dark.ledRight);
}

static void testTubeDuty() {
  CHECK(tubeDuty(0) == 0, "level 0: %u", tubeDuty(0));
  for (int level = 0; level < 256; level++) {
    CHECK(tubeDuty(level) <= TUBE_DUTY_MAX, "level %d: %u past %u", level, tubeDuty(level),
          TUBE_DUTY_MAX);
    if (level > 0) {
      CHECK(tubeDuty(level) >= tubeDuty(level - 1), "level %d: %u below level %d's %u", level,
            tubeDuty(level), level - 1, tubeDuty(level - 1));
    }
  }
}

static void testLedDuty() {
  CHECK(ledDuty(0) == 0, "level 0: %u", ledDuty(0));
  CHECK(ledDuty(255) == PWM_RANGE, "level 255: %u", ledDuty(255));
  for (int level = 1; level < 256; level++) {
    CHECK(ledDuty(level) >= ledDuty(level - 1), "level %d: %u below level %d's %u", level,
          ledDuty(level), level - 1, ledDuty(level - 1));
  }
}

// An E1.31 data packet for `universe` from the source whose CID is all `source`, its slots
// holding their own numbers, 1 for slot 1.
static size_t sacnPacket(uint8_t *p, uint16_t universe, uint16_t slots, uint8_t options,
                         uint8_t source = 1, uint8_t sequence = 7) {
  static const uint8_t ACN_ID[12] = {'A', 'S', 'C', '-', 'E', '1', '.', '1', '7', 0, 0, 0};
  memset(p, 0, SACN_PACKET_MAX);
  p[1] = 0x10;
  memcpy(p + 4, ACN_ID, sizeof ACN_ID);
  p[21] = 0x04;
  memset(p + 22, source, CID_LEN);
  p[43] = 0x02;
  p[111] = sequence;
  p[112] = options;
  p[113] = universe >> 8;
  p[114] = universe & 0xff;
  p[117] = 0x02;
  p[123] = (slots + 1) >> 8;
  p[124] = (slots + 1) & 0xff;
  for (uint16_t slot = 1; slot <= slots; slot++) {
    p[125 + slot] = static_cast<uint8_t>(slot);
  }
  return 126 + slots;
}

// One packet to a follower that has heard nothing yet.
static Sacn takeFresh(const uint8_t *p, size_t len, uint8_t *out) {
  SacnFollower follower;
  return follower.take(p, len, 1, 54, 2, out);
}

static void testSacn() {
  uint8_t p[SACN_PACKET_MAX];
  uint8_t out[2] = {0, 0};

  size_t len = sacnPacket(p, 1, 512, 0);
  Sacn got = takeFresh(p, len, out);
  CHECK(got == Sacn::frame && out[0] == 54 && out[1] == 55, "a full frame: %d, %u %u",
        static_cast<int>(got), out[0], out[1]);

  len = sacnPacket(p, 2, 512, 0);
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::ignored, "another universe: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 512, 0x80);
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::ignored, "preview data: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 512, 0x40);
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::ignored, "stream terminated, nothing followed: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 512, 0);
  p[125] = 0xdd;
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::ignored, "another start code: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 512, 0);
  p[123] = 0;
  p[124] = 0;
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::ignored, "a property count of 0: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 54, 0);
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::short_frame, "a frame ending at 54: %d", static_cast<int>(got));

  len = sacnPacket(p, 1, 55, 0);
  got = takeFresh(p, len, out);
  CHECK(got == Sacn::frame && out[0] == 54 && out[1] == 55, "a frame ending at 55: %d, %u %u",
        static_cast<int>(got), out[0], out[1]);

  len = sacnPacket(p, 1, 512, 0);
  got = takeFresh(p, 125, out);
  CHECK(got == Sacn::ignored, "a datagram shorter than the headers: %d", static_cast<int>(got));
  got = takeFresh(p, 126 + 54, out);
  CHECK(got == Sacn::short_frame, "a datagram cut short of its slots: %d", static_cast<int>(got));
}

// What one follower makes of a run of packets: the source it follows, the others, the order.
static void testSacnFollowing() {
  uint8_t p[SACN_PACKET_MAX];
  uint8_t out[2] = {0, 0};
  SacnFollower follower;
  const auto take = [&](uint8_t source, uint8_t sequence, uint8_t options) {
    const size_t len = sacnPacket(p, 1, 512, options, source, sequence);
    return follower.take(p, len, 1, 54, 2, out);
  };

  Sacn got = take(1, 10, 0);
  CHECK(got == Sacn::frame, "the first source: %d", static_cast<int>(got));
  got = take(2, 50, 0);
  CHECK(got == Sacn::other_source, "a second source: %d", static_cast<int>(got));
  got = take(2, 51, 0x40);
  CHECK(got == Sacn::other_source, "the second source terminating: %d", static_cast<int>(got));
  got = take(1, 9, 0);
  CHECK(got == Sacn::ignored, "a packet one behind: %d", static_cast<int>(got));
  got = take(1, 10, 0);
  CHECK(got == Sacn::ignored, "the same sequence again: %d", static_cast<int>(got));
  got = take(1, 11, 0);
  CHECK(got == Sacn::frame, "the next packet: %d", static_cast<int>(got));
  got = take(1, 200, 0);
  CHECK(got == Sacn::frame, "a jump back of more than 19, a restart: %d", static_cast<int>(got));
  got = take(1, 201, 0x40);
  CHECK(got == Sacn::terminated, "the source followed terminating: %d", static_cast<int>(got));
  got = take(2, 52, 0);
  CHECK(got == Sacn::frame, "the second source, once the first went: %d", static_cast<int>(got));
  follower.lose();
  got = take(1, 0, 0);
  CHECK(got == Sacn::frame, "the first source again, after a loss: %d", static_cast<int>(got));
}

int main() {
  testSacn();
  testSacnFollowing();
  testDark();
  testTubeDuty();
  testLedDuty();
  if (failures > 0) {
    fprintf(stderr, "cateyes: %d checks failed\n", failures);
    return EXIT_FAILURE;
  }
  printf("cateyes: all checks pass\n");
  return EXIT_SUCCESS;
}

// An E1.31 data packet read for the cateyes' channels, apart from the network so it is tested on
// the host (test/test.cpp). After Wrist's receiver, on `last-version-with-wrist`.

#pragma once

#include <stddef.h>
#include <stdint.h>
#include <string.h>

namespace cateyes {

// E1.31's network-data-loss timeout: a universe silent this long is lost.
constexpr uint32_t SACN_TIMEOUT_MS = 2500;

// Room for a full universe: 126 bytes of headers and 512 slots.
constexpr size_t SACN_PACKET_MAX = 638;

enum class Sacn : uint8_t {
  // Not a DMX data packet for this universe, or a malformed one, or one that arrived after a
  // newer one from the same source: it says nothing about the cateyes.
  ignored,
  // From another source than the one followed, which is not listened to until that one goes.
  other_source,
  // The source followed is going away: stop following now rather than wait out the timeout.
  terminated,
  // For this universe, but its slots stop before the cateyes' channels.
  short_frame,
  // The cateyes' channels, copied out.
  frame,
};

constexpr size_t CID_LEN = 16;

inline uint16_t be16(const uint8_t *p) {
  return static_cast<uint16_t>((p[0] << 8) | p[1]);
}

inline uint32_t be32(const uint8_t *p) {
  return (static_cast<uint32_t>(be16(p)) << 16) | be16(p + 2);
}

// Follows one source on the universe, the first heard; the rig has one sender, the brain, and
// a second is not merged or arbitrated, only ignored until the first goes. Within the source
// followed, a packet that arrived after a newer one is dropped as E1.31 says: one whose
// sequence number is up to 19 behind the last, where a bigger step back is a sender that
// restarted.
class SacnFollower {
 public:
  // Reads one packet. On a frame, `count` levels from DMX address `address` go into `out`.
  Sacn take(const uint8_t *p, size_t len, uint16_t universe, uint16_t address, uint8_t count,
            uint8_t *out) {
    static const uint8_t ACN_ID[12] = {'A', 'S', 'C', '-', 'E', '1', '.', '1', '7', 0, 0, 0};
    if (len < 126 || be16(p) != 0x0010 || memcmp(p + 4, ACN_ID, sizeof ACN_ID) != 0 ||
        be32(p + 18) != 0x00000004 || be32(p + 40) != 0x00000002 || p[117] != 0x02 ||
        be16(p + 113) != universe) {
      return Sacn::ignored;
    }
    const uint8_t *cid = p + 22;
    if (following_ && memcmp(cid, cid_, CID_LEN) != 0) {
      return Sacn::other_source;
    }
    const uint8_t options = p[112];
    // Preview data is for a console's visualiser, never for a fixture.
    if (options & 0x80) {
      return Sacn::ignored;
    }
    if (options & 0x40) {
      if (!following_) {
        return Sacn::ignored;
      }
      following_ = false;
      return Sacn::terminated;
    }
    const uint8_t sequence = p[111];
    if (following_) {
      const int8_t ahead = static_cast<int8_t>(sequence - lastSequence_);
      if (ahead <= 0 && ahead > -20) {
        return Sacn::ignored;
      }
    }
    // The property count includes the start code, so a count of 0 is malformed.
    const uint16_t properties = be16(p + 123);
    if (p[125] != 0x00 || properties == 0) {
      return Sacn::ignored;
    }
    const size_t slots = properties - 1u;
    const size_t first = address - 1u;
    if (slots < first + count || len < 126 + first + count) {
      return Sacn::short_frame;
    }
    memcpy(out, p + 126 + first, count);
    memcpy(cid_, cid, CID_LEN);
    lastSequence_ = sequence;
    following_ = true;
    return Sacn::frame;
  }

  // The source followed has gone silent past the timeout: listen to whichever comes next.
  void lose() {
    following_ = false;
  }

 private:
  bool following_ = false;
  uint8_t cid_[CID_LEN] = {};
  uint8_t lastSequence_ = 0;
};

}  // namespace cateyes

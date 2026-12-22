# New Year's party show

**What this file is for.** Everything needed to build this one show: the rig, the machine,
the inputs, what the show does and the rules the code follows. It is written for whoever
writes the code, human or LLM. The order to build it in is [`TODO.md`](TODO.md). Facts about the hardware itself are in
[`OWNED-DEVICES.md`](OWNED-DEVICES.md). What each fixture channel and value means is in the
fixture definitions `fixtures/UKing-ZQ02015.qxf` and
`fixtures/HQ-Power-VDPLPS36B2-LED-Pinspot-PAR36.qxf`; the pad's controls are in
`fixtures/ShanWan-PC PS3 Android.qxi` and `fixtures/ShanWan-XBOX 360 For Windows.qxi`. This
file does not repeat them.

Party: the evening of 31 December 2026, at home, with children. Values marked *(default)* were
picked to keep moving and may change; everything else is decided.

---

## The show in one paragraph

Guests pick the music from their phones through a Spotify Jam. Four moving heads and one wash
light follow it: brightness always tracks the music, a dance show runs when it is loud and a
calm show when it is quiet. A cheap wireless gamepad lets the children take over the show
type, the colour, the gobo and where the heads point; a minute after they put it down the
automatic shows return. At midnight one fixed moment plays, whatever anyone is pressing.

## The system

```
  guests' phones ── Spotify Jam ──► Spotify on the Mac
                                          │
                               macOS Multi-Output Device
                                   │              │
                              Focusrite     virtual audio device
                                   │              │
                         Monkey Banana speakers   ▼
                                              the program ◄── gamepad receiver (USB HID)
                                                  │       ◄── the Mac's clock
                                                  ▼
                                    USB DMX widget ("the piggy")
                                                  │  DMX-512, one universe
                                 head 1 ─ head 2 ─ head 3 ─ head 4 ─ wash ─ terminator
```

One program, written in Rust, runs on the Mac. It reads three inputs (sound, gamepad,
clock), decides one frame of DMX, and sends it out through the widget. It is never in the
path of the music.

### The machine

| | |
|---|---|
| Show and development machine | `riverrain`. The current Spotify no longer runs on `eyeson`, so the development machine is the show machine too |
| Target | Apple silicon only |
| How it runs | As a LaunchAgent in the logged-in session, kept alive, its output in a log file. Not from an SSH shell: macOS gives the microphone only to a program started in the user's session, after one approval at the keyboard |
| USB | The Mac has USB-C only, so the Focusrite, the DMX widget and the gamepad receiver go through a hub with USB-A ports *(default)* |
| Lid | Closed during the party; the Mac is set never to sleep |

This rig has no cabinet, no Raspberry Pi, no emergency stop, no arming step, no sACN or
DMX in, no network output and no telemetry to Memory. The show runs from the moment the program starts.

### DMX out

- **The widget:** the piggy. Working Rust code to drive it exists, outside this
  repository.
- **Cabling:** the piggy's pigtail, then the fixtures in one chain, with a 120 Ω terminator
  in the last one's output.
- **One universe**, framed as `DESIGN.md` gives for the cabinet's wired DMX: the same frame
  rate, every frame padded to a full 512 slots.

## The fixtures

Addresses and modes are set when the rig is patched; this file fixes none of them.

### Moving heads: the four UKing ZQ02015

Numbered 1 to 4, left to right as the audience sees them.

**What the show does with their channels:**

- **Dimmer:** brightness maps onto the band where the head is lit. The dark band is used
  only for blackout.
- **Strobe:** always shutter open. The show has no strobe.
- **Automatic mode and reset:** always in the ranges that do nothing.
- **Light strips:** off *(default)*.
- **Colours used:** the eight solid ones *(default)*.
- **Gobos used:** open and the eight still ones *(default)*.
- **Pan and tilt:** the real travel is not measured, so movement stays well inside the
  nominal travel.
- **Noise:** the motors are loud, so the calm show barely moves them.

**Settings on each head's own display** are as `OWNED-DEVICES.md` gives them, with the
address and mode matching the patch.

### The wash: the HQ Power VDPLPS36B2

Patched in its 3-channel mode. With no dimmer channel, its brightness is its colour scaled.

## Sound

Spotify on the Mac plays to a macOS Multi-Output Device, which feeds two devices side by
side: the Focusrite USB audio interface, and through it the Monkey Banana speakers; and a
virtual audio device written for this show. The Focusrite is the clock master and the
virtual device has drift correction on. Because the program only listens to the virtual
device, the music plays on if the program stops.

The Mac hosts the Spotify Jam. Guests join by QR code and add tracks from their own phones.

**The ear** is the part of the program that listens. It hears one of two inputs, chosen
when the program starts:

| Input | When | Hears |
|---|---|---|
| The Mac's internal microphone | From the first build | The room: speakers and voices alike |
| The virtual audio device | The last build | Exactly what Spotify plays |

Either way the ear hands the show the same three things:

- **Loudness now:** one value per frame, fast enough that a beat shows.
- **Loudness lately:** a slow average over several seconds.
- **When** they were measured.

The show knows nothing else about the music: no tempo, no track name, no Spotify data.

## The gamepad

The wireless gamepad and its receiver. What it is, its two stick modes and its faults are in
`OWNED-DEVICES.md` and its pad profiles; the rules below follow from them.

### The rules that follow

- **Home is never read and never needed.** It is physically covered on the night. If the
  receiver vanishes, that is a lost device like any other, and the program looks for the
  receiver's own ID to return.
- **The program opens the pad exclusively**, as raw HID.
- **Only controls that behave the same in both stick modes are used.** That excludes B, the
  right stick and the 4-way stick.
- **A stick gives a direction, never an amount**, so both stick modes behave alike. A
  threshold around centre keeps a resting analog stick from counting as pushed.
- **The pad's presence cannot be known; only change can.**
- **A held control is still held through a short gap** in the link *(default: a quarter of
  a second)*.
- **The lights are the only feedback** a child gets.

### What each control does

| Control | Does |
|---|---|
| Start | Steps to the next show type |
| Select, held | Blackout while held |
| Left trigger 1 / 2 | Next / previous colour |
| Right trigger 1 / 2 | Next / previous gobo |
| Left stick | Moves the heads |
| Y, A, X, held | A pose each, while held |
| Home, B, right stick, 4-way stick, stick clicks | Ignored |

**Active and idle.** The pad is active from the moment one of the used controls changes,
and idle once none has changed for 60 seconds. Ignored controls never count.

## What the show does

Each frame is built in layers; a later layer wins over an earlier one.

### Show type

Two types: **dance** and **calm**.

- **Pad idle:** chosen from loudness lately. Above a threshold, dance; below a lower one,
  calm; in between, whichever it was. Each choice holds for a minimum time, so a gap between
  tracks does not flip it. In silence the last type stays.
- **Pad active:** chosen by Start, which steps through the types. The automatic choice is
  suspended until the pad goes idle.

**Dance:** the heads run a few movement patterns, slow enough to read, changing every so
often together with the colour and the gobo. The wash takes the heads' colour.

**Calm:** the heads stand nearly still on a wide, soft look, warm colours, open or gentle
gobos. The wash carries the room.

### The children's choices

While the pad is active:

- **Colour and gobo** are what the triggers last set, on all four heads. Until a trigger is
  pressed, the show's own colour and gobo continue. The wash follows the heads' colour,
  using the colour the definition gives for that wheel position.
- **The left stick** moves all four heads together, mirrored left to right, so pushing
  sideways fans the beams out or closes them and pushing up or down tilts them all. They
  move at one fixed speed while the stick is held and stay where they are when it is let
  go. From the first stick movement the show's own movement pauses.
- **Y, A and X** each snap the heads to a pose while held *(default: all to the ceiling
  centre, a fan, crossed pairs)*. On release the heads return to where they were. Poses are
  aimed by eye in the room.

When the pad goes idle, the automatic show takes back colour, gobo and movement.

### Brightness

The heads' dimmers and the wash follow loudness now, in every show type and under every
choice above. The wash is softer and slower than the heads and never fully dark
*(default)*. If the ear has gone quiet or stale, brightness holds at a steady low level.

### Blackout

While Select is held, the heads' dimmers and the wash go to zero. Nothing else changes:
position, colour and gobo stay, so the look is back the instant it is released. This is a
toy, not a safety stop; the rig has none.

### Midnight

At 00:00:00 on 1 January 2027, by the Mac's clock in its local time, and for one minute
*(default)*: all heads white, open gobo, full brightness, sweeping wide; the wash at full.
Brightness does not follow the music, and the pad is ignored entirely, Select included.
Afterwards the dance show resumes and the pad works again.

A test trigger fires the same moment at a time given when the program starts, for
rehearsal.

## When things go wrong

| Event | The show |
|---|---|
| Pad off, asleep or out of range | Goes idle after 60 seconds; automatic shows |
| Pad receiver unplugged, or turned into another device | Same; reopened when it returns |
| Ear's input gone or silent | Steady low brightness; show type stays |
| DMX widget unplugged | Logged and retried; the heads hold their last look |
| Program restarted | Runs at once; no memory of the children's choices |
| Program stopped | The heads hold their last look; the music plays on |

## Rules for the code

- **The patch is not written in Rust.** Where each fixture sits comes from a QLC+ workspace
  file (`.qxw`) made for this rig; what its channels and value ranges mean comes from the
  fixture definition files (`.qxf`). The build reads both and generates a struct per
  fixture with a named field per channel. No address, channel offset or range boundary
  appears as a number in the show's code. A fact a definition lacks is measured and added
  to the definition.
- **Poses live in the workspace too**, as QLC+ scenes: where a head points is a measurement
  taken in the room, not a constant.
- **What is written in code is what is a choice:** thresholds, speeds, durations, which
  colours and gobos the show uses.
- **Inputs are state, handed in.** The ear and the pad each run on their own thread and
  publish their newest snapshot; the show reads the snapshots once per frame and takes them
  as arguments. Nothing that can block runs on the frame loop.
- **A press is a counter, not a flag**, so a press shorter than a frame is still seen.
- **A snapshot carries the time it was taken**, so an input that has gone quiet is a stale
  snapshot, and the show decides what stale means.
- **A fault that can go away by itself is soft:** an unplugged widget, receiver or audio
  device is logged, retried with backoff, and costs only what it provides. The program never
  exits over one.
- **A fault that waiting cannot fix stops the program at once**, at startup where possible,
  with a message naming the cause.
- **A layer not yet built is absent, not stubbed.**
- **This is its own rig**, `cerebellum`, a crate beside the brain in this repository. Its
  patch is `clockwork.qxw`, the workspace the brain reads too. The existing sculpture rig is
  not changed.

- **The ear comes back from `last-version-with-ear` as a crate of its own**, `ear/`, beside
  `cerebellum` and outside `cortex`, which it no longer belongs to. Its analysis returns as it
  was; its capture, written for Linux's ALSA, is replaced by a portable one.

Earlier work in the repository that can be reused, on a git tag: moving-head aiming with the
reading of QLC+ scenes as poses on `last-version-with-mouth`.

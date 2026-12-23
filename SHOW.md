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
light follow it: brightness always tracks the music, and the show moves to its tempo and
takes on its mood, calm, groove or dance. A cheap wireless gamepad lets the children take
over the colour, the gobo and where the heads point, and black out the room; a short while
after they put it down the automatic show returns. At midnight one fixed moment plays,
whatever anyone is pressing.

## The system

```
  guests' phones ── Spotify Jam ──► Spotify on the Mac
                                          │
                                      Focusrite ─── loopback ─────┐
                                          │                       ▼
                               Monkey Banana speakers        the program ◄── gamepad receiver (USB HID)
                                                                  │      ◄── the Mac's clock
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
| USB and power | The Mac charges through MagSafe, which leaves both its USB-C ports free: one goes straight to the Focusrite, so its audio has a bus to itself; the other to a hub with USB-A ports, for the DMX widget and the gamepad receiver |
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
- **Colours used:** by the automatic show, the eight solid ones; by the children, every one
  the wheel has, the split ones too.
- **Gobos used:** by the automatic show, open and the eight still ones; by the children, the
  shaking ones too.
- **Pan and tilt:** the real travel is not measured, so movement stays well inside the
  nominal travel.
- **Noise:** the motors are loud, so the calm mood barely moves them.

**Settings on each head's own display** are as `OWNED-DEVICES.md` gives them, with the
address and mode matching the patch.

### The wash: the HQ Power VDPLPS36B2

Patched in its 3-channel mode. With no dimmer channel, its brightness is its colour scaled.

## Sound

Spotify on the Mac plays to the Focusrite USB audio interface, and through it the Monkey
Banana speakers, as any program plays to its output. The Focusrite routes inside itself:
what the Mac plays on its first pair reaches the monitor outputs, and is also handed back to
the Mac as a pair of recording channels, a loopback. The ear listens to that pair. No virtual
device, no Multi-Output Device and no driver are installed, so nothing of the program's sits
in the kernel, and the music plays on if the program stops.

**The program owns the Focusrite's routing.** It sets the routing it needs when the
Focusrite appears, after a replug or a power cycle, and whenever it finds it changed, and
reads it back. The same routing is stored in the device once, by hand, so the device comes up
with it even without the program; the program itself never stores, as each store wears the
device's flash. The Focusrite is
used as converters only: inputs to the Mac, the Mac to outputs, and its mixer not at all.
The routing for desk use and for the party is the same: the front-panel inputs to the Mac's
first recording channels, the Mac's first pair to the monitor outputs, the front-panel
inputs to the first headphones and the Mac's first pair to the second, everything else
straight through, and the loopback in place of two recording channels nothing feeds.

The Mac hosts the Spotify Jam. Guests join by QR code and add tracks from their own phones.

**The ear** is the part of the program that listens. It hears one of two inputs, chosen
when the program starts:

| Input | When | Hears |
|---|---|---|
| The Mac's internal microphone | From the first build | The room: speakers and voices alike |
| The Focusrite's loopback | From the direct feed's build on | Exactly what the Mac plays |

Either way the ear hands the show the same things:

- **Loudness now:** one value per frame, fast enough that a beat shows.
- **Loudness lately:** a slow average over several seconds.
- **Music or silence:** the ear's call, with hysteresis, so a quiet bridge is not silence.
- **Onsets:** a counter of the hits it hears, and how dense they have been lately.
- **Tempo:** beats per minute, how sure the ear is of it, and where in the beat it is now.
- **Tone:** how bright the sound has been lately: its high frequencies against its low.
- **When** they were measured.

**Tempo** comes from the onsets: the ear keeps their strength over the last several seconds
and looks for the period at which that pattern best repeats itself, within the range dance
music lives in, folding half and double tempo into it. How sharply one period stands out is
how sure it is. The beat's position is kept by lining that period up with the onsets as
they come, so it runs on through a beat that is not played. Through silence the last tempo
is kept but marked unsure; a new track starts from scratch.

**Tone** comes from the ear splitting the sound into a low and a high band and comparing
their loudness, slowly. What it reads depends on the microphone and the room as much as on
the music, so the show takes it as dark or bright against its own average over the last few
minutes, not against a fixed value.

The show knows nothing else about the music: no track name, no key, no Spotify data. Happy
or sad, major or minor, is beyond the ear; mood is read from what it can hear.

## The gamepad

The wireless gamepad and its receiver. What it is, its modes and its faults are in
`OWNED-DEVICES.md` and its pad profiles; the rules below follow from them. It is read by the
thumb, `thumb/`.

### The rules that follow

- **The pad works in all three of its modes**: binary or analog sticks under the receiver's
  first identity, and its Xbox identity. Children press Home, so the show cannot count on
  any one of them. Home is covered on the night all the same: switching identities while
  the program holds the pad has panicked macOS once. If the receiver vanishes, that is a lost
  device like any other, and the program looks for either of its identities to return.
- **The program opens the pad exclusively**, as raw HID.
- **Only controls that work in all three modes are used.** That excludes the right stick.
  The 4-way stick is read as four buttons, which every mode has; in the binary mode it also
  moves the left stick's axes, which then do not count as the left stick.
- **A button is read from how hard it is pressed where the pad says so**, not from its bit:
  the bits chatter, B's from a touch on Home.
- **A stick gives a direction, never an amount**, so every mode behaves alike: each axis is
  -1, 0 or +1. A resting band and a threshold around it keep a resting stick, off centre or
  not, from counting as pushed.
- **The pad's presence cannot be known; only change can.**
- **A held control is still held through a short gap** in the link *(default: a quarter of
  a second)*.
- **The lights are the only feedback** a child gets.

### What each control does

| Control | Does |
|---|---|
| B, held | Blackout while held |
| Either stick clicked in, held | Full brightness while held |
| Left trigger 1 / 2 | Next / previous colour |
| Right trigger 1 / 2 | Next / previous gobo |
| Left stick | Moves the heads |
| 4-way stick | Moves the heads, faster |
| X | Switches between all heads alike and mirrored |
| Y | Switches between all heads alike and opposite |
| A, held | Each head moves fast and at random while held |
| Home, Select, Start, right stick | Nothing |

**Active and idle.** The pad is active from the moment any button is pressed or released or
the left stick changes direction, ignored controls included, and stays active while B or a
stick click is held or either stick is pushed. It goes idle once none of that has happened for a while, and at
once when the receiver is lost.

## What the show does

Each frame is built in layers; a later layer wins over an earlier one.

### The automatic show

While the pad is idle, the music runs the show: its tempo sets how fast things move and
when they change, and its mood sets what they look like.

**Mood** is read from two things the ear hears:

- **Drive:** how much the music pushes. Loudness lately, how dense the onsets are, and the
  tempo, the last only where the ear is sure of it.
- **Tone:** dark or bright, from the ear's tone.

Drive picks one of three moods, **calm**, **groove** and **dance**, with hysteresis and a
minimum time in each, so a quiet bridge or a gap between tracks does not flip it. In
silence the mood stays. Tone is not a mood of its own: it shades the colours within one.

**Time is counted in beats.** Beats make bars of four, and bars make phrases of eight
*(default)*. Everything that changes, changes on a beat, and the larger changes on the
first beat of a phrase. Where the ear is not sure of the tempo, the show keeps counting at
the last sure tempo, or a slow one of its own if it never had one, and changes on that
instead; nothing waits for a beat that does not come.

**The music's own sections set the phrase.** The ear hears where the beat is, but not which
beat starts a bar: kicks on every beat sound alike. What it does hear is a new section, a
drop or a breakdown, as the last couple of beats sounding unlike the ones before, in
loudness, punch or brightness. A new section starts a new phrase where it started, so the
show's bars and phrases line up with the music's from then on, and its larger changes land
on the music's.

**Moves are sent early.** The ear, the widget and the motors each take a moment between a
beat in the room and a head moving to it, so each move is sent that much before its beat.

**A change of mood** takes effect at the next phrase, never in the middle of one.

#### Movement

Movement is figures: a path for each head's spot, the same kind of spot the children steer.
A figure takes a whole number of bars, so faster music moves the heads faster, and the
heads come round on the phrase. The three ways the children can move the heads, alike,
mirrored and opposite, are the show's too.

**The motors do the moving.** A figure is given to the heads as targets on the beat, each
held until the next, with the motor speed that gets the head there in the time it has; the
head's own motor control makes the motion between. Streamed frame by frame, a slow move
stutters. Only the children's steering and A's wild paths stream, at the motors' fastest.

- **Calm:** the heads drift, each on its own, to somewhere new every couple of bars, gliding
  slowly the whole way, and taking their turns. The motors are loud, so calm barely moves
  them.
- **Groove:** smooth figures, circles, figures of eight and wide sweeps, one round per
  phrase or half-phrase, alike or mirrored, as a target every beat. Each is reached early in
  its beat and held a moment, so the beat shows in the movement. A new figure or a new way of
  moving them together every few phrases.
- **Dance:** the heads step from spot to spot on the beat, rather than glide, in pairs,
  mirrored or opposite: back and forth within a bar, and across the square into its first
  beat, so the downbeat is the big move. On fast music, on beats 1 and 3 only. A new
  pattern every phrase or two.

#### Colour

From the eight solid colours. Each mood has its own set, and tone picks within it: a dark,
bass-heavy sound the deep colours, a bright one the light colours. Tone, like mood, takes
effect on a phrase.

- **Calm:** few and near each other, changing seldom, every few phrases: blue and light blue
  when the sound is dark, pink, orange and white when it is bright.
- **Groove:** a wider set, changing on the phrase: blue, green, pink and orange when dark,
  light blue, yellow, green and pink when bright.
- **Dance:** strong contrasts, changing every phrase, and in pairs when the heads move in
  pairs, so heads 2 and 4 wear a colour well apart from 1 and 3: red, blue, green and
  orange when dark, yellow, light blue, pink and white when bright.

The wash takes the heads' colour, or heads 1 and 3's when they are in pairs.

#### Gobo

Open and the eight still gobos only: never a shaking one, never the wheel's own rotation.
The gobo changes less often than the colour, on the phrase, and never on the same beat as a
colour change, so the two wheels do not turn at once.

- **Calm:** open, circle and rose: large and soft.
- **Groove:** petals, star flower and twister.
- **Dance:** dots, triangles and virus: busy, so the beams break up as they move.

#### Between tracks

When the ear calls silence, the heads go on with what they were doing at the last sure
tempo, slowing to calm's drift if the silence lasts. When music comes back the ear finds
its tempo afresh, and the show follows from the next phrase it counts.

### The children's choices

While the pad is active:

- **Alike, mirrored or opposite.** As the pad becomes active, every head does the same. X switches to
  mirrored and back: heads 1 and 3 still do the same, while 2 and 4 snap to the mirror image
  of their spot, left for right, move mirrored, and take the colour and gobo halfway round
  each wheel from theirs. Y does the same with up for down: opposite. X and Y also switch
  between mirrored and opposite, and pressing again the one that led there switches back to
  alike, which snaps the heads together again.
- **Colour and gobo** are what the triggers last set, on all four heads, or as above when
  mirrored. Until a trigger is
  pressed, the show's own colour and gobo continue. The wash follows the heads' colour,
  using the colour the definition gives for that wheel position.
- **The left stick and the 4-way stick** move the heads' spot the way they are pushed,
  sideways or up and down on the surface the heads face, not their pan and tilt; the 4-way
  stick faster. As the pad becomes active the heads snap together to the spot that is the
  least movement for them all, and the sticks take them from there. They move at a fixed
  speed while a stick is held and stay where they are when it is let go. While the pad is
  active the show's own movement pauses. B and the stick clicks change only brightness;
  movement, colour and gobo run on under them.
- **A** overrides movement while held, as B overrides brightness: each head goes fast along
  a random path of its own, while alike, mirrored or opposite and the sticks run on
  underneath. On release each head comes back, as fast, to where those have it by then.

When the pad goes idle, the automatic show takes back colour, gobo and movement, from
wherever the children left the heads, from the next phrase it counts; until then the heads
hold what the children left.

### Brightness

The heads' dimmers and the wash follow loudness now, in every mood and under every
choice above. The wash is softer and slower than the heads and never fully dark
*(default)*. If the ear has gone quiet or stale, brightness holds at a steady low level.

### Blackout and full

While B is held, the heads' dimmers and the wash go to off; while a stick is clicked in and
held, to full. Blackout wins when both are held. Nothing else changes: position, colour and
gobo stay, so the look is back the instant they are released. This is a toy, not a safety
stop; the rig has none.

### Midnight

At 00:00:00 on 1 January 2027, by the Mac's clock in its local time, and for one minute
*(default)*: all heads white, open gobo, full brightness, sweeping wide; the wash at full.
Brightness does not follow the music, and the pad is ignored entirely, B included.
Afterwards the automatic show resumes and the pad works again.

A test trigger fires the same moment at a time given when the program starts, for
rehearsal.

## When things go wrong

| Event | The show |
|---|---|
| Pad off, asleep or out of range | Goes idle once nothing has come in for a while; automatic shows |
| Pad receiver unplugged, or switched to its other identity | Idle at once; reopened under either identity when it returns |
| Ear's input gone or silent | Steady low brightness; the mood stays, and the show counts on at the last sure tempo |
| DMX widget unplugged | Logged and retried; the heads hold their last look |
| Focusrite unplugged or switched off | Waited for; its routing set again when it returns |
| Focusrite there, but its routing cannot be read or set | The program stops, saying why |
| Program restarted | Runs at once; no memory of the children's choices |
| Program stopped | The heads hold their last look; the music plays on |

## Rules for the code

- **The patch is not written in Rust.** Where each fixture sits comes from a QLC+ workspace
  file (`.qxw`) made for this rig; what its channels and value ranges mean comes from the
  fixture definition files (`.qxf`). The build reads both and generates a struct per
  fixture with a named field per channel. No address, channel offset or range boundary
  appears as a number in the show's code. A fact a definition lacks is measured and added
  to the definition.
- **What is written in code is what is a choice:** thresholds, speeds, durations, which
  colours and gobos the show uses.
- **Inputs are state, handed in.** The ear and the pad each run on their own thread and
  publish their newest snapshot; the show reads the snapshots once per frame and takes them
  as arguments. Nothing that can block runs on the frame loop.
- **A press is a counter, not a flag**, so a press shorter than a frame is still seen.
- **The ear's snapshot carries the time it was taken**, so an ear that has gone quiet is a
  stale snapshot, and the show decides what stale means. The pad's needs no time: the thumb
  republishes it several times a second, and takes it idle itself when nothing comes in.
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

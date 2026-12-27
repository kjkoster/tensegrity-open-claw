# TODO — the New Year's party show

The order to build the show in [`SHOW.md`](SHOW.md).

Every build is a complete party system, adds one thing to the one before, and takes an
hour or two; if time runs out, the last build that works is the show. A build that is done is
deleted from this file, and so is anything that only concerned it.

---

## Builds

| Build | Adds | Done when |
|---|---|---|
| 6 | The direct feed: Spotify through the Focusrite, whose routing the program writes and stores, AD/DA with no mixer, with a loopback the ear listens to in place of the microphone | A track plays through the speakers, and the lights follow it with the room silent and the speakers turned down |
| 7 | The ear's tempo, onsets lately, tone and sections, written and tried on the microphone, revisited on the direct feed | On a few known tracks the logged tempo is the track's, or half or double it, within a beat per minute, and sure of it; a new track's within a few seconds; a dark and a bright track read apart, and their drops and breakdowns are heard |
| 8 | The automatic show, written and tried on the microphone, revisited on the direct feed: mood, counting in beats and phrases, figures, colour and gobo by mood; quieter heads, from taking one apart to see how its fan noise can be reduced | The heads move on the beat; it runs an hour unattended without looking stuck; a loud and a quiet track each bring up their own mood, without flicker between them; changes land on the music's phrases; the heads' fans are not heard over a quiet track |
| 9 | The wash, following the music | The room has a glow that breathes with the music |

## Open questions

To settle when the build that needs them comes up.

- **Commissioning:** the pad goes idle after 10 seconds without a press or change, short for
  testing; make it 30 seconds (`INACTIVE_AFTER` in `thumb/src/lib.rs`).
- **The thumb:** `SHOW.md` holds a control through a short gap in the link; the thumb does
  not yet.
- **Build 6:** the routing, as agreed: the front-panel inputs to the Mac's first recording
  channels and on to the first headphones, the Mac's first pair to the monitor outputs and
  the second headphones, everything else straight through, the loopback on recording 17
  and 18 in place of ADAT 7 and 8, and the mixer unused. Its table is in
  `cerebellum/src/focusrite.rs`. Cerebellum sets it whenever the Focusrite appears or is found
  changed, and never stores it; it is stored once by hand with
  `cargo run --release -p cerebellum --example focusrite -- store`.
- **Build 6:** if the loopback fails, the fallback is a Core Audio process tap on Spotify,
  from macOS 14.2: a capture of its own on Core Audio's interface, since cpal cannot open one.
- **Build 7:** the tempo is now heard from flux, by candidate beat grids with a backbeat and
  a dancing prior. On six test tracks it heard each one's tempo most of the time; it missed
  where live bands drift, and in Gasoline's intro it was wrong and sure of it. Triple time,
  as in Fairytale of New York, still comes out at two thirds, and a slow opening of even
  plucking, as in Zorba's Dance, at double. `sure` now means how far the tempo beats its
  rival: retune `TEMPO_TRUSTED_FROM` in `cerebellum/src/music.rs` to it, on the direct feed.
- **Build 7:** a new track's tempo takes from a few seconds to half a minute. Spotify plays
  gapless and the ear seldom hears the silence that restarts it, so a new track's tempo must
  overtake the last one's in the ear's memory; try it on tracks played back to back.
  Knowing exactly when a track changes would need macOS's Now Playing, which `SHOW.md` keeps
  the show out of: a design change, if wanted.
- **Build 7:** sections are heard from loudness, punch and brightness, tuned on synthetic
  music: on the microphone they came often, about every 16 beats. On real tracks, check that
  drops and breakdowns are heard and steady music is not cut up, `SECTION_CHANGE` in
  `ear/src/config.rs`.
- **Build 7:** the ear learns its noise floor from the quietest moments it hears, so started
  while music already plays, with no quiet moment in it, it can take the music for the
  room's noise and never hear music at all. Start the program before the music, until this
  is looked at; on the direct feed, silence is digital silence.
- **Build 8:** how early the moves are sent, `LEAD_S` in `cerebellum/src/music.rs`, is a
  guess: once the show is locked to the beat, film the heads with the music and set it so
  the moves land on the beat.
- **Build 8:** what the heads' motor speed channel does is guessed, not measured: how fast
  the motors move at its fastest and its slowest, and how it runs between. Time a pan sweep
  at a few values and correct `FASTEST_DEG_S`, `SLOWEST_DEG_S` and `motor_speed` in
  `cerebellum/src/look.rs`; also whether the heads use Pan Fine and Tilt Fine, and what a
  head does when its target changes mid-move.
- **Build 8:** the frame loop and the widget fall behind now and then, by a few milliseconds
  and by a whole frame. Run a release build, not `cargo run`'s debug one; keep macOS's App
  Nap off the program and give its frame loop and widget threads a time-critical priority;
  and either send fewer frames a second, the widget's wire frame leaving little room at
  forty, or have the widget queue the next frame while one is on the wire. The automatic
  show hardly notices a missed frame, its moves being targets; the streamed ones do.
- **Build 8:** the LED ring around each head's main lens is kept off. Sweep its colour
  selection band on a head and record in `fixtures/UKing-ZQ02015.qxf` which colour each
  stretch gives, and whether they line up with the colour wheel's; then put the rings in
  `SHOW.md` and have the automatic show colour them by mood, with the wheel.
- **Build 8:** the heads move inside a bounding box per head, kept as scenes in the QLC+
  workspace, which the program reads as the limits of its moves. The scenes are set in QLC+
  with the gamepad, through its input profile, aiming each head at the box's corners.
- **The repository:** the piggy comes in as the `dmx-piggy` crate by path, from the local copy in
  `dmx-piggy/`, which git ignores, so a fresh clone does not build. Upstream what changes, clean
  the repository up and publish the crate to crates.io, then depend on the published version.
  While at it, think about trying RDM: the heads may support it.
- **Commissioning:** the `sacn-relay` LaunchAgent on `riverrain`, which lends the
  widget to QLC+, holds it exclusively, so `cerebellum` cannot open it while the agent runs.
  Unloaded for the party: `launchctl bootout gui/$(id -u)/org.kjkoster.dmx-piggy.sacn-relay`.
- **Commissioning:** `riverrain`'s connections: charging through MagSafe, which frees both
  USB-C ports; one USB-C port straight to the Focusrite, for the music, on a bus of its own;
  the other to the hub, with the DMX widget and the gamepad receiver on it. Sharing the hub
  with the Focusrite's audio streams is a suspect in the widget falling behind; with the
  Focusrite on its own port, see whether that stops.

  ```
                   mains
                     │
                  MagSafe
                     │
            ┌──────────────────┐
            │    riverrain     │
            │  (MacBook Air)   │
            └──┬────────────┬──┘
          USB-C 1        USB-C 2
               │            │
               │         USB hub
               │          │    │
        Focusrite 18i20   │    └── gamepad receiver (the thumb)
         (music in/out)   │
               │          └─────── DMX widget (the piggy)
     Monkey Banana                       │
       speakers                     DMX to the heads
  ```
- **Commissioning:** only two of the four heads are here and set up. The other two,
  when they arrive: address and mode checked against the workspace, `Soud` `oFF`, `bLnd`
  hold, `rPAN` and `rTiL` `no`.
- **Commissioning:** tighten every screw on the heads' housings: they are not thread-locked,
  and some have come loose.
- **Commissioning:** review and set the heads' bounding boxes in QLC+, on site.
- **Commissioning:** the Monkey Banana speakers go on the Focusrite's line outputs 9 and 10,
  which carry the Mac's first pair as the monitor outputs do; monitor 2 is dead.
- **Commissioning:** start the Jam from the party organiser's playlist, and print its QR code
  on a sheet for the guests.
- **Commissioning:** print and laminate the children's cheat sheet for the pad, and charge
  the pad's batteries.
- **Build 6, commissioning:** connect `riverrain` to the Wi-Fi on site.
- **Build 8:** a MacBook sleeps when its lid is closed without an external display, whatever
  its sleep setting says; how `riverrain` stays awake with the lid closed.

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
| 10 | Midnight, with its test trigger | A rehearsal fires on the second and hands back cleanly |
| 11 | Spotify Jam, hosted on `riverrain`, on the Premium account hosting needs; no code | A guest's phone joins the Jam, adds a track, and it plays |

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
- **Build 6:** the crosstalk heard between monitors 1 and 2 is taken to be the mixer, which
  fed them, its gains unreadable; routed straight from the Mac's first pair, check it is gone.
- **Build 6:** if the loopback fails, the fallback is a Core Audio process tap on Spotify,
  from macOS 14.2: a capture of its own on Core Audio's interface, since cpal cannot open one.
- **Build 6:** `target/focusrite-routing-stored.txt` holds the routing the Focusrite came up
  with before the save test, which `probe -- unsave` puts back and stores.
- **Build 7:** on the microphone the ear was seldom sure of the tempo, `sure` between 0.08
  and 0.3 where synthetic music gave 0.45 to 0.8, and settled on 63 BPM, likely half the
  track's. The show only follows the ear's beat from `TEMPO_TRUSTED_FROM` in
  `cerebellum/src/music.rs`, tuned on the synthetic music, so it ran on its own count, off
  the beat. On the direct feed: see how sure the ear is, and retune the threshold to it.
- **Build 7:** if it is still unsure, take the onsets from spectral flux, the rise in each
  frequency band, as beat trackers do, instead of the rise of one broadband envelope; the
  removed `spectral.rs`, before `9742bf4`, computed flux already.
- **Build 7:** a new track's tempo takes about 13 seconds: the window fills, and a jump must
  hold `TEMPO_PERSIST_S` in `ear/src/config.rs`, made long against breakdowns before the
  onset count held the tempo through them. Bring it back to a few seconds; take a new tempo
  at once after a large section change, since Spotify plays gapless and the ear seldom hears
  the silence that restarts it; perhaps a shorter window. Knowing exactly when a track
  changes would need macOS's Now Playing, which `SHOW.md` keeps the show out of: a design
  change, if wanted.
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
- **Commissioning:** review and set the heads' bounding boxes in QLC+, on site.
- **Build 6, commissioning:** connect `riverrain` to the Wi-Fi on site.
- **Build 8:** a MacBook sleeps when its lid is closed without an external display, whatever
  its sleep setting says; how `riverrain` stays awake with the lid closed.

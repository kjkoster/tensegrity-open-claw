# TODO — the New Year's party show

The order to build the show in [`SHOW.md`](SHOW.md).

Every build is a complete party system, adds one thing to the one before, and takes an
hour or two; if time runs out, the last build that works is the show. A build that is done is
deleted from this file, and so is anything that only concerned it.

---

## Builds

| Build | Adds | Done when |
|---|---|---|
| 3 | The pad: blackout on B, active and idle, the left stick steering the heads | In each of the pad's three modes, holding B blacks out the room and the left stick points the beams; left alone, the pad goes idle and the music takes the heads back |
| 4 | The triggers: colour and gobo | Every colour and gobo can be reached from the pad; the look takes them back when the pad goes idle |
| 5 | A: the heads go wild | Holding A sends each head fast on its own random way, and on release they come back under the pad's control |
| 6 | Spotify through the Focusrite; no code | A track plays through the speakers and the brightness follows it |
| 7 | The wash, following the music | The room has a glow that breathes with the music |
| 8 | The ear's tempo, onsets lately and tone, brought back from before commit `9742bf4`, which removed them as unused | On a few known tracks the logged tempo is the track's, or half or double it, within a beat per minute, and a dark and a bright track read apart |
| 9 | The automatic show: mood, counting in beats and phrases, figures, colour and gobo by mood; quieter heads, from taking one apart to see how its fan noise can be reduced | It runs an hour unattended without looking stuck; a loud and a quiet track each bring up their own mood, without flicker between them; changes land on the music's phrases; the heads' fans are not heard over a quiet track |
| 10 | Midnight, with its test trigger | A rehearsal fires on the second and hands back cleanly |
| 11 | Spotify Jam, hosted on `riverrain`. Hosting needs a Premium account, which the current one is not; no code | A guest's phone joins the Jam, adds a track, and it plays |
| 12 | The virtual audio device replaces the microphone | The lights follow the music with the room silent and the speakers turned down |

## Open questions

To settle when the build that needs them comes up.

- **Build 3:** the pad goes idle after 10 seconds without a press or change, short for
  testing; make it 30 seconds (`INACTIVE_AFTER` in `thumb/src/lib.rs`).
- **Build 3:** which way the left stick's up reads in the Xbox mode is assumed, not measured;
  and whether pushing it up tilts the beams up depends on how the heads hang.
- **Build 3:** `SHOW.md` holds a control through a short gap in the link; the thumb does
  not yet.
- **Build 8:** the ear learns its noise floor from the quietest moments it hears, so started
  while music already plays, with no quiet moment in it, it can take the music for the
  room's noise and never hear music at all. Start the program before the music, until this
  is looked at.
- **The repository:** the piggy comes in as the `dmx-piggy` crate by path, from the local copy in
  `dmx-piggy/`, which git ignores, so a fresh clone does not build. Upstream what changes, clean
  the repository up and publish the crate to crates.io, then depend on the published version.
  While at it, think about trying RDM: the heads may support it.
- **Commissioning:** the `sacn-relay` LaunchAgent on `riverrain`, which lends the
  widget to QLC+, holds it exclusively, so `cerebellum` cannot open it while the agent runs.
  Unloaded for the party: `launchctl bootout gui/$(id -u)/org.kjkoster.dmx-piggy.sacn-relay`.
- **Commissioning:** only two of the four heads are here and set up. The other two,
  when they arrive: address and mode checked against the workspace, `Soud` `oFF`, `bLnd`
  hold, `rPAN` and `rTiL` `no`.
- **Build 6, commissioning:** connect `riverrain` to the Wi-Fi on site.
- **Build 9:** a MacBook sleeps when its lid is closed without an external display, whatever
  its sleep setting says; how `riverrain` stays awake with the lid closed.
- **Build 12:** the virtual audio device is written for this show, and no build yet covers
  writing it.

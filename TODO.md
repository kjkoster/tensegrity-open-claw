# TODO — the New Year's party show

The order to build the show in [`SHOW.md`](SHOW.md).

Every build is a complete party system, adds one thing to the one before, and takes an
hour or two. When one works it is tagged `nye-build-<n>`; if time runs out, the last tag is
the show. A build that is done is deleted from this file, and so is anything that only
concerned it.

---

## Builds

| Build | Adds | Done when |
|---|---|---|
| 3 | The ear back from `last-version-with-ear`, as a crate of its own outside `cortex`, its ALSA capture replaced by a portable one; the internal microphone, and loudness to the dimmers | A clap near the Mac flashes all four heads |
| 4 | Spotify through the Focusrite; no code | A track plays through the speakers and the brightness follows it |
| 5 | The wash, following the music | The room has a glow that breathes with the music |
| 6 | The dance show | It runs an hour unattended without looking stuck |
| 7 | The calm show, and the automatic choice between the two; quieter heads, from taking one apart to see how its fan noise can be reduced | A loud and a quiet track each bring up their own show, without flicker between them; the heads' fans are not heard over a quiet track |
| 8 | Midnight, with its test trigger | A rehearsal fires on the second and hands back cleanly |
| 9 | Spotify Jam, hosted on `riverrain`. Hosting needs a Premium account, which the current one is not; no code | A guest's phone joins the Jam, adds a track, and it plays |
| 10 | The pad: Select, Start, active and idle | A child can black out the room and switch shows; it reverts a minute after the pad is put down |
| 11 | The triggers: colour and gobo | Every colour and gobo can be reached from the pad |
| 12 | The left stick | A child can point the beams, and the pad still goes idle when left alone |
| 13 | Y, A and X: poses | Three buttons give three clearly different looks |
| 14 | The virtual audio device replaces the microphone | The lights follow the music with the room silent and the speakers turned down |

## Open questions

To settle when the build that needs them comes up.

- **Build 3:** `cerebellum` uses neither `cortex` nor `cortex-build`. Its own small build
  script reads `clockwork.qxw` and the definitions and generates the code it needs.
- **Build 3:** the piggy comes in as the `dmx-piggy` crate by path, from the local copy in
  `dmx-piggy/`, which git ignores, so a fresh clone does not build. Upstream what changes, clean
  the repository up and publish the crate to crates.io, then depend on the published version.
  While at it, think about trying RDM: the heads may support it.
- **Build 3, commissioning:** the `sacn-relay` LaunchAgent on `riverrain`, which lends the
  widget to QLC+, holds it exclusively, so `cerebellum` cannot open it while the agent runs.
  Unloaded for the party: `launchctl bootout gui/$(id -u)/org.kjkoster.dmx-piggy.sacn-relay`.
- **Build 3, commissioning:** only two of the four heads are here and set up. The other two,
  when they arrive: address and mode checked against the workspace, `Soud` `oFF`, `bLnd`
  hold, `rPAN` and `rTiL` `no`.
- **Build 4, commissioning:** connect `riverrain` to the Wi-Fi on site.
- **Build 6:** a MacBook sleeps when its lid is closed without an external display, whatever
  its sleep setting says; how `riverrain` stays awake with the lid closed.
- **Build 14:** the virtual audio device is written for this show, and no build yet covers
  writing it.

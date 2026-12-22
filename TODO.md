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
| 3 | This program: the patch, the widget, the internal microphone, loudness to the dimmers, one fixed look | A clap near the Mac flashes all four heads |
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

- **Build 3, before any code:** the repository layout. The show program is a different
  binary from the cabinet's brain, on a different machine and OS, so where it lives and what
  it shares with the existing crates is decided first.
- **Build 3:** how the piggy's Rust code, which is outside this repository, comes into the
  program, and whether code to read the workspace and definitions and generate the fixture
  structs exists or is new work.
- **Build 3, commissioning:** only two of the four heads are here and set up. The other two,
  when they arrive: address and mode checked against the workspace, `Soud` `oFF`, `bLnd`
  hold, `rPAN` and `rTiL` `no`.
- **Build 4, commissioning:** connect `riverrain` to the Wi-Fi on site.
- **Build 6:** a MacBook sleeps when its lid is closed without an external display, whatever
  its sleep setting says; how `riverrain` stays awake with the lid closed.
- **Build 14:** the virtual audio device is written for this show, and no build yet covers
  writing it.

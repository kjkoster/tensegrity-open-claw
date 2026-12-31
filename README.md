# Tensegrity Open Claw

Code and hardware configuration for the Tensegrity Open Claw sculpture. **This file is how to set
up and operate the system**, whatever show it runs: the Pis, the cabinet's wiring, the network,
the OS, building and deploying, and QLC+. What one show does, and its fixtures, are in
[`SHOW.md`](SHOW.md); where code goes and why, in [`DESIGN.md`](DESIGN.md); the hardware we
own, in [`OWNED-DEVICES.md`](OWNED-DEVICES.md).

The system is four parts:

- **`chaos-pi`** — a Raspberry Pi in the cabinet running the `brain` daemon. It reads its
  sensors, runs the show, and sends one DMX universe two ways: out of the RS-485 HAT
  as wired DMX-512, and over the network as E1.31 sACN. It also runs the telemetry: the
  broker, and Memory, which records the OSC every device sends and relays it onto the broker.
- **Wired fixtures** — on the HAT's DMX line.
- **Wireless fixtures** — on `chaos-pi`'s WiFi, following the sACN universe.

---

# The Pi controller (`chaos-pi`)

`brain` is cross-built on the Mac for `aarch64-unknown-linux-musl`; the Pi gets only the
binary. Once per Mac: `rustup target add aarch64-unknown-linux-musl`.

## Access

Every address below is `clockwork.dot`'s: the Pi's interfaces — the wired segment for a
laptop, the WiFi access point, WireGuard for remote access over 4G, and the 4G uplink — and the
Mac's.

- SSH alias **`chaos-pi`** → the Pi's WireGuard address, user `kjkoster`, key
  `~/.ssh/id_rsa` (`IdentitiesOnly yes`). The Mac is a WireGuard peer routing that single
  address, not a general VPN. The tunnel's config is not versioned here.
- SSH alias **`chaos-pi-deploy`** → the same Pi: the alias `deploy-chaos-pi.sh` connects by.

WireGuard is point-to-point with no multicast, so anything reaching the Pi over the tunnel
must unicast.

## Networking

- **NetworkManager runs every connection on the Pi** from profiles in the repo. The
  profiles are templates: the deploy fills their `@…@` placeholders with what
  `clockwork.dot` says about the Pi — the WiFi's SSID, passphrase and channel, the addresses,
  gateways and DHCP ranges — using `clockwork/pi_network.py`, so each is written once, in the dot. A
  placeholder the dot does not fill stops the deploy before anything reaches the Pi.
- **The access point**, `pi/chaos-pi/claw-ap.nmconnection`, and **the wired segment**,
  `pi/chaos-pi/claw-eth0.nmconnection`, are both in shared mode: DHCP for laptops, DNS relayed, clients
  routed out over 4G. Anything that must be found by address sets its own, outside the DHCP
  range (DESIGN §2.6). A deploy that changes a profile brings it up again, which drops that
  network's clients for a few seconds.

### 4G uplink

The modem (OWNED-DEVICES) runs in MBIM mode: ModemManager drives it as `cdc-wdm0` with
interface `wwan0`, and NetworkManager brings the link up as its `cellular` connection.
ModemManager can neither keep it off 2G nor report signal in dBm, so Stem publishes its 0–100
signal quality.

> ⚠️ **The `cellular` profile is not in the repo.** Its APN, SIM and routing metrics (4G the
> default route, the WiFi and wired networks local) live only in
> `/etc/NetworkManager/system-connections/cellular.nmconnection` on the Pi.

**The watchdog** is `pi/chaos-pi/4g-watchdog.sh`, installed to `/usr/local/sbin/` with its `.service`
and `.timer`; only the timer is enabled, running a check every minute. Its configuration — the
modem's USB vendor, ping targets, tunnel address, thresholds — is at the top of the script;
change the repo's copy, since the next deploy overwrites the Pi's. On consecutive failed pings
through the modem it escalates, touching the modem alone (why: DESIGN §3.2): NetworkManager
reconnects it, then ModemManager resets it, then it is re-enumerated on the USB bus, again for
as long as the outage lasts; the thresholds are the script's. When the internet is up but the
tunnel is not, it restarts `wg-quick`.

```
systemctl list-timers 4g-watchdog.timer
journalctl -t 4g-watchdog
cat /run/4g-watchdog/consecutive-failures
sudo /usr/local/sbin/4g-watchdog.sh
```

## Attached hardware

What the cabinet holds whatever the show; a show's fixtures are in its QLC+ workspace.

| Device | Interface | Notes |
|---|---|---|
| The DMX HAT | 40-pin header + PL011 UART | wired DMX-512 out; see [the HAT](#the-dmx-hat) |
| Cabinet door (the face) | GPIO | e-stop, left and right buttons, their lamps through hardware PWM, on the pins `brain/src/face.rs` names; patched as the `Face` fixture |

The cabinet has no off switch: the Pis are never shut down, only lose power, so nothing on
the rig may depend on a clean shutdown.

## OS configuration (once)

### Boot configuration

Every boot setting the rig needs is in [`pi/chaos-pi/config-claw.txt`](pi/chaos-pi/config-claw.txt), with the
reason for each beside it. `config.txt` stays as Raspberry Pi OS ships it apart from a last
line, `include config-claw.txt`. `deploy-chaos-pi.sh` copies the file to `/boot/firmware/` on every
deploy, appends the include line if it is missing, and says when either changed. It never
reboots: a changed boot configuration waits for your `sudo reboot`.

### Serial / UART for wired DMX

- `raspi-config` → Interface → Serial: **login shell = No, hardware = Yes**.
- `sudo systemctl disable --now serial-getty@ttyAMA0.service hciuart`
- Reboot, then confirm `ls -l /dev/serial0` → `ttyAMA0`.

`brain` checks both at startup and panics with the remediation if either is wrong.

### Face lamps

The boot configuration routes the two hardware PWM channels to the lamps' pins. Confirm with
`ls /sys/class/pwm/pwmchip0`; without them `brain` stops at startup with `no PWM`.

### DMX timing

- **Full 512-slot frame** — the actual fix for cheap receivers; `brain` pads the wired frame
  (why: DESIGN §2.2).
- **`disable_pvt=1`** — removes firmware voltage/temperature timing jitter.
- **`force_turbo=1`** *(optional)* — pins the CPU clock; can go to save heat and power. Confirm
  with `vcgencmd get_config force_turbo`.
- **Real-time scheduling** — each thread of the brain sets its own core and priority (DESIGN
  §1.6). Confirm with `ps -L -o tid,psr,cls,rtprio,comm -p $(pgrep -x brain)`.

### Clock

The Pi has no RTC: `systemd-timesyncd` sets it from the Debian NTP pool once the network is up,
and until then it comes from `fake-hwclock` and is stale. Check with `timedatectl`. The brain
judges the [show times](#show-times) against the clock as it stands and corrects itself the
frame after NTP steps it; its log says `show: the clock is NTP-synchronised` (or `is not`) and
prints the show table again when that changes.

## The DMX HAT

`brain` generates the DMX break itself, so direction is manual, on a GPIO; the HAT's switches
and wiring are set for that, as `OWNED-DEVICES.md` has them. Its pigtail is female; check each
fixture's connector gender, since some makers reverse the convention. Put a **120 Ω terminator** in the DMX out of the last device.

## systemd

- `brain/brain.service` → `/etc/systemd/system/brain.service`, restarting the brain whenever
  it stops, with no scheduling settings — each thread sets its own.
- `sudo systemctl restart brain`; `journalctl -u brain -f`.
- **Disabled** for the DMX serial: `serial-getty@ttyAMA0.service`, `hciuart`.

The deploy also installs `stem.service`, the watchdog's unit and timer, the network
profiles, and the [telemetry](#telemetry-on-chaos-pi). Stem's unit is a template too, its
broker's address filled from Stem's MQTT edge in the dot.

## Build & deploy

From the Mac at the repo root: `./deploy-chaos-pi.sh`

It renders the Pi's network profiles and Stem's unit from `clockwork.dot` into
`target/chaos-pi-deploy/`, builds `brain` and Memory on the Mac, rsyncs what the Pi runs — the
binaries and the brain's unit, Stem's daemon, Python modules and broker configuration,
`pi/chaos-pi/`, `pi/deploy-lib.sh` and the rendered files — to
`chaos-pi:tensegrity-open-claw/`, then runs
`pi/chaos-pi/remote-deploy.sh` there. That installs each file, and restarts a service only when one of
its files changed, saying which were left alone; a restart that fails stops the deploy with
an error. The list of what ships is written out in `deploy-chaos-pi.sh`, so adding something is a
decision.

### The boards on `chaos-pi`'s USB

The Cat Eyes' firmware is built on every deploy, with `cateyes/build.sh` (`arduino-cli`, the
core pinned in `cateyes/sketch.yaml`), and shipped to `binaries/cateyes.bin`. Last, the remote deploy
finds every board on the Pi's USB by the MAC its chip reports and flashes it with the firmware
of the device whose `mac` that is in `clockwork.dot`; that restarts every board, flashed or
not. A board is written only when its image changed. `esptool` is Debian's, installed by the
deploy.

- **A new board** stops the deploy, naming its MAC: add `mac <mac> chip <chip>` to its
  device's address in `clockwork.dot`, the chip as esptool names it, e.g.
  `wifi 10.0.10.4 mac 5c:cf:7f:01:02:03 chip esp8266`, and deploy again. The deploy flashes it
  as that chip, and esptool refuses a board whose chip is another.
- **Its serial log**: `./attach.sh` from the Mac, or `./attach.sh <device>`. It finds the
  board the same way, restarts it so the log starts at boot, and runs until Ctrl-C.

### The patch

The build reads `clockwork.qxw` and the `.qxf` definitions in `fixtures/` and compiles the patch in,
so **saving in QLC+ and deploying** is how a repatch reaches the rig (why: DESIGN §1.1). Every
definition a patched fixture names must be committed to `fixtures/`; the build never reads
QLC+'s library. `<Address>` in the `.qxw` is 0-based: DMX address 1 is `<Address>0</Address>`.

| you do this in QLC+ | the build does this |
|---|---|
| patch a fixture nothing drives | unused constant → dead-code warning |
| delete or rename one the daemon drives | every use site stops compiling |
| repatch to a mode lacking a channel the code writes | the field is gone, or a capability trait is no longer implemented |
| repatch so the channel count and the mode disagree | fails: re-pick the mode in QLC+'s Fixture Manager |
| overlap two fixtures' slots | fails, naming both and their spans |
| name two fixtures so they yield the same Rust constant | fails |
| patch a fixture outside the first universe | fails |
| change the E1.31 output's universe or port | the brain listens and sends there |
| change the E1.31 output's unicast address or port | fails unless they are where `clockwork.dot` has the brain's sACN receiver bind |
| switch the E1.31 output to multicast | fails: the brain only receives a console by unicast |
| remove the E1.31 output from the first universe | fails |
| reference a `.qxf` that is not committed | fails, naming the manufacturer and model |
| patch a fixture whose shutter, Effect or Maintenance channel marks no off band | fails, naming the band the e-stop needs marked |

The startup log names the patch the running binary was built from; check the spans there after
any repatch:

```
brain: 6 fixtures
brain:   Face @ 1–2 — Clockwork Chaos Face, 2 Channel
brain:   ZQ02015 [2] @ 6–17 — UKing ZQ02015, 12 Channel
brain:   ZQ02015 [3] @ 18–29 — UKing ZQ02015, 12 Channel
brain:   ZQ02015 [4] @ 30–41 — UKing ZQ02015, 12 Channel
brain:   ZQ02015 [5] @ 42–53 — UKing ZQ02015, 12 Channel
brain:   Cateyes @ 54–55 — Clockwork Chaos Cateyes, 2 Channel
brain: 24 e-stop overrides
```

### Show times

The rig plays only during the shows in `brain/shows.rs`, which says where the rig stands and
how each kind of day plays. Edit it and deploy. The build resolves the city's zone and every
show's instants and dark stretches offline, and fails on:

| | |
|---|---|
| a city it does not know | fails, naming it |
| a city name more than one country has | fails, listing the `"City, Country"` spellings |
| a time it cannot read | fails, with the expected form, `"2026-10-21 13:00"` |
| a time in the hour the clocks skip, or the one they pass twice | fails |
| a stop not after its start | fails, naming the show |
| a show starting before the one above it ends | fails, naming the show |

The startup log lists the site, whether the clock is synchronised, and every show yet to end
with its kind, and for a dusk show day its dark stretches; check it after a change.

### What the brain reports

The brain sends its OSC, and the face's, to Memory, as `fixtures/brain.oscquery.json` and
`fixtures/face.oscquery.json` have them; Memory records it and relays it onto the broker,
retained, at the address without its leading slash. It logs a `rig: …` or `show: …` line on
each change. `/brain/rig` is the rig state and `/brain/show` the show state, test mode
included.

Every device reports the shared blocks it implements under its own name: `sys/<device>/…`
(what it runs on), `wifi/<device>/…`, `dmx/<device>/…` (where it sits on the universe) and
`health/<device>/…`, so `sys/#`, `wifi/#`, `dmx/#` and `health/#` each read the whole rig.

### E-stop

The cabinet's e-stop is a **show-stop over DMX, not a power cut**: every fixture stays powered.
If a load ever needs a real cut, switch a relay on its feed from the button's spare contact.

While it is pressed, or its two contacts agree (a cable or contact fault), the rig holds the
last frame it sent with these overrides (why: DESIGN §1.2):

| channels | held at |
|---|---|
| light — dimmers, emitters, value / lightness, status LEDs, lamps | 0 |
| shutter / strobe | closed if the fixture has it, otherwise open, strobe off |
| Effect and Maintenance groups — programs, macros, resets, settings | their *no function* band |
| anything that spins continuously | its *rotation stop* band |
| everything else — position, speeds, wheels, hue / saturation, CMY | where it was |

- It acts on the frame as it goes out, so it stops a [takeover](#taking-the-rig-over) too.
- The held frame goes out continuously at the normal rate.
- Twisting the button out releases it; the live frame goes out at once.
- **Every time the brain starts, it waits for the e-stop**: after a power-up, a crash, a
  restart or a deploy alike. Hold the e-stop pressed for `ESTOP_ARM_HOLD_US` in
  `cortex/src/config.rs`, without a break, then release it, and the rig runs. Pressed at
  start, the hold counts from then. Until the release, blackout under the overrides above
  goes out, and a console cannot take over. There is no cue at the cabinet: the face's lamps
  are dark, like everything else.
- The show runs on underneath: `/brain/show` keeps reporting; `/brain/rig` is the rig state
  and `/face/estop` the button.
- A shutter, Effect or Maintenance channel whose `.qxf` marks no band for the stop fails the
  build. Mark it in the definition; never guess a value.

Set every fixture's own **DMX-loss behaviour to hold last values**, unless its section in
DESIGN says otherwise, so a cable fault behaves like the stop.

```
rig: awaiting the e-stop — hold it for 500 ms, then release it; the stop frame goes out until then
rig: e-stop held — release it to start
rig: e-stop released — the frame goes out
rig: e-stop pressed — holding the last frame, 32 channels overridden
rig: shutdown — releasing the sACN source (3 terminate frames)
```

---

# Telemetry on `chaos-pi`

Stem's broker; and Memory, recording the OSC every device sends into GreptimeDB on an external
SSD and relaying it onto the broker. Why it is built this way: DESIGN §3.9. `deploy-chaos-pi.sh`
installs it after everything the show needs, so a deploy that fails here leaves the rig up.

## What runs

| Unit | What | Installed from |
|---|---|---|
| `mosquitto.service` | Stem's broker, loopback only | Debian's `mosquitto`, with `stem/stem.conf` in its include directory |
| `greptimedb.service` | GreptimeDB, data on `/tank/greptimedb`, loopback only | the release pinned in `pi/chaos-pi/greptime.version`, in `/opt/greptimedb`, set up by `greptimedb.toml` |
| `memory.service` | Memory: the OSC every device sends, its own included, into Greptime's `rig` database and relayed onto the broker; `health/memory` | `memory/`, built on the Mac, in `/usr/local/bin/memory` |

To watch the broker from the Mac:

```
ssh -L 1883:localhost:1883 chaos-pi
mosquitto_sub -h localhost -v -t '#'
```

- **The first deploy is long**: Greptime's release comes over 4G, filling it so SSH to
  `chaos-pi` times out meanwhile. It downloads again only when its pin changes.

## The SSD on `/tank`

One ext4 partition labelled `memory`, mounted on `/tank` from `pi/chaos-pi/fstab-tank`, which
the deploy puts in `/etc/fstab`; after a power cut ext4 replays its journal and is checked at
boot before it mounts. The Pi boots without it; Greptime does not start without it.
The deploy never unmounts it: a changed line is applied with a remount, a change of device
waits for a reboot. A new or wiped SSD is formatted, which erases it, with
`sudo mkfs.ext4 -L memory /dev/sda1`.

## The recordings

One database, `rig`, kept forever. One table per first level of the OSC address — `brain`,
`dmx`, `sys`, `memory` and so on — with the rest of the address in the `topic` tag, numbers in
`value` (flags as 1/0), words and NaN in `text`, and the time received in
`greptime_timestamp`. A table appears once its addresses first arrive.

```
ssh chaos-pi journalctl -u memory -n 20
ssh chaos-pi "curl -s 'localhost:4000/v1/sql?db=rig' --data-urlencode 'sql=SHOW TABLES'"
```

Memory logs when GreptimeDB's answer changes: `ok`, or why it cannot write.

---

# QLC+ on the Mac

Stock QLC+, for two jobs: holding the patch in [`clockwork.qxw`](clockwork.qxw), and taking the rig over
by hand.

## Installing the fixture definitions (once, and after any change to `fixtures/`)

```
cp fixtures/*.qxf ~/Library/Application\ Support/QLC+/Fixtures/
```

Then **quit and relaunch QLC+**, and check *Fixture Manager → Add fixture…* lists every model
in `fixtures/`: QLC+ skips a definition that fails to parse silently. Do not put them inside
`/Applications/QLC+.app`: that library is indexed by a manifest, editing the bundle breaks its
signature, and an update wipes it.

## Taking the rig over

The workspace's E1.31 output unicasts, at a priority above the brain's, to the address and
port the brain binds; `clockwork.qxw` holds the output and `clockwork.dot` the binding. Open
the workspace and drive anything — Simple Desk for raw channels, or a scene — and
the rig is yours within a frame:

```
sacn: takeover by <source> cid=… priority=200
sacn: released by <source> … — internal engine resumes
```

- **Takeover needs priority strictly above 100**, the brain's own; a source at 100, every
  sACN default, is ignored (why: DESIGN §1.2).
- **QLC+ sends the full universe.** Channels you have not touched go out as 0; the show's look
  is gone until you release.
- **There is a blackout between the output going live and your first value.** Raise something
  before enabling the output if that matters.
- **Handback takes about 2.5 s.** QLC+ does not send E1.31's stream-terminated bit, so the
  data-loss timeout does the work.
- **The e-stop beats a takeover.** Release it and your universe goes out again at once.
- **Simple Desk faders are not saved.** A persistent look is a Scene.

## If nothing reaches the rig

- **The output interface.** QLC+ re-picks it when it loads a workspace and can land on
  loopback; `UID` in the `.qxw` shows which it chose. It must be the Mac's address on the
  network that reaches the brain's.
- **The route.** `ping` the address in the output. The brain binds that address alone; if it
  is not up at startup the bind retries with backoff, and the journal says
  `sacn: receive failed: Cannot assign requested address`.
- **Multicast.** The output must be unicast; it cannot cross WireGuard at all.
- **Priority.** 100 or below is ignored by design.

---

# The Cat Eyes

Two magic eye tubes and their LEDs on a NodeMCU, a wireless fixture on `chaos-pi`'s WiFi. It
follows the universe while the brain sends it one, and is dark otherwise (why: DESIGN, the
Cat Eyes).

## Build & flash

On a USB port of `chaos-pi`, the deploy builds and flashes it, as for any board there (above),
and `./attach.sh` shows its log. `cateyes/build.sh`, which the deploy runs, runs the host
tests, `cateyes/test.sh`, generates `cateyes/generated.h` from `clockwork.dot`,
`clockwork.qxw` and `fixtures/cateyes.qxf`, then compiles into `target/cateyes/`. A repatch
or a change to its address in the dot reaches it with the next deploy.

On the Mac's USB instead, its port from `arduino-cli board list`, after `cateyes/build.sh`:

```
arduino-cli upload --profile nodemcu --port <port> --input-dir target/cateyes cateyes
arduino-cli monitor --port <port> --config baudrate=74880
```

The log's first line says the reset cause, the network and the patch it was built for, and
whether the tube table is measured. Then a line as it joins the WiFi, and one each time it
starts following sACN or goes dark, with why.

## Bench check

The driver board carries 250 V. The eyes move only when the universe drives them: run the brain,
or take it over from QLC+ through the brain, and set the Cateyes fixture's two channels.

- **Tubes out of their sockets, with the multimeter.** Black lead on ground, red on the driver
  board's terminal 1 for a channel. As that channel's level rises it swings negative by several
  volts, and back as the level falls.
- **Tubes in.** Allow the heaters their warm-up before reading anything into a dark tube. Each
  tube's bars close as its channel rises, the left tube on the fixture's first channel, and each
  LED brightens with its tube, dark with the bars at rest.
- **The stream.** The log says `following sACN` while frames arrive, and the board's blue LED
  is lit steadily. Stop the stream and, after the E1.31 timeout, the log says `sACN lost, dark`,
  both eyes go dark, and the blue LED goes back to a short flash once a second.
- **The tube table is a placeholder** until measured, so the bars need not move evenly with the
  level; that is not a fault.

# Tensegrity Open Claw — Owned Devices

**What this file is for.** The physical hardware we own, and the facts about each device
itself: model, ratings, connectors, quirks, the settings that live in the device. How the
system is set up and uses them is [`README.md`](README.md).

On a Tensegrity / Kultlab project we test with our own fixtures and usually rent pro fixtures
via Kultlab for the show; on a private project we are mostly limited to what is here. Soldering,
MCUs on breadboards and opening devices up to mod them are all on the table — the ball's angle
grinder is the example — and the basic electronic components are on hand.

---

## Machines

| Machine | Details |
|---|---|
| `riverrain` | MacBook Air M2, a newer macOS than Monterey, USB-C ports only, local user `kjkoster`. The development machine. |
| `eyeson` | MacBook Air 13-inch 2015, dual-core Intel Core i7 at 2.2 GHz, 8 GB RAM, Intel HD Graphics 6000 with 1536 MB, macOS Monterey 12.7.6 (its last), on which the current Spotify no longer runs, two USB-A ports, no Ethernet port, local user `kjkoster`. |
| Spare Raspberry Pis | Several, at least one a Pi 4, some with more than 1 GB of RAM. Among them `memory-pi`, decommissioned after dying repeatedly: a Raspberry Pi 3 Model B, 1 GB RAM, on a DINner Plate holder, with a 64 GB SD card. |
| ESP32 DIN-rail controllers | Two Waveshare ESP32-S3-RS485-CAN-U: an ESP32-S3 with an RS-485 and a CAN interface, in a DIN-rail case. Not in use yet. |

## The cabinet

A Rittal ABS fibre box, about 60 × 60 × 20 cm, with a DIN rail.

| Device | Details |
|---|---|
| Door (the face) | An emergency stop (twist-to-unlock smash button, two contacts) and two green momentary pushbuttons, left and right, each with a green LED lamp. |
| Raspberry Pi (`claw-pi`) | Raspberry Pi 3 Model B Plus Rev 1.3, 1 GB RAM (905 MB usable), on a DINner Plate Pi DIN rail holder, local user `kjkoster`. 64-bit Debian 13 (Trixie), a 6.9 GB root partition. Named `claw-pi` for historical reasons. |
| DMX HAT | Zihatec RS422/485 HAT Rev D, on the Pi's 40-pin header and its PL011 UART. DIP switches, 1 to 4: **S1** OFF ON OFF ON, direction (DE/RE) on GPIO18 (S1.4), automatic direction (S1.3) off, GPIO18 high transmits; **S2** OFF OFF ON ON, half-duplex, Y→A and Z→B inside; **S3** ON OFF ON ON, termination on (the HAT is at the end of the bus), 4k7 bias, pull-down on B and pull-up on A. K2 terminal block to a female 3-pin XLR pigtail: A data+ to pin 3, B data− to pin 2, shield to pin 1. |
| USB hub | 12 V powered, needed so as not to overload the Pi's USB ports; one charge port. |
| External SSD | Samsung T7, 500 GB (465.8 GiB), USB-C, with a DIN rail clip, on the Pi's USB hub. |
| Multiport USB charger | Durata, 100–240 V 50–60 Hz 0.8 A in, 5 V 4.4 A out at most across four AUTO-ID ports: each offers the fastest standard charging current it detects, and a Pi simply takes 5 V. |
| PoE injector | For the camera. |
| Ethernet hub | On its own power supply. |

## Connectivity

| Device | Details |
|---|---|
| 4G modem | Huawei E3372 USB stick, Vodafone-branded, USB vendor `12d1`, in MBIM mode. |
| SIM | Odido 4G, 4 GB monthly data bundle. Its address on Odido's network is publicly routable, with no DNS name. |
| WireGuard server | `wg` / `wg.kjkoster.org`, a VM on Google Cloud. |
| USB Ethernet adapter | One; location unknown. |
| Ethernet leads | A long outdoor UTP lead, short leads, and spares. |
| DMX widget (the piggy) | Flying Pig Systems / High End HOG 3PC USB DMX widget. 5-pin DMX out, with a 5-pin to 3-pin pigtail. |

## Sensors and sound

| Device | Details |
|---|---|
| 2-channel audio interface | Alesis io\|2, a 2-channel USB AD/DA converter, USB `0x13b2:0x0008`. Balanced main outs (TRS). |
| 8-channel audio interface | Focusrite Scarlett 18i20, first generation, USB AD/DA converter, firmware 1100, the last. On macOS it needs no driver: it is a standard USB audio device, which macOS's `usbaudiod` holds whenever it is plugged in, in use or not. Its clock runs at 44.1, 48, 88.2 or 96 kHz, as the host sets it. Its stream descriptors offer two settings: 20 channels from the Mac and 18 to it, described as good up to 48 kHz, and 16 and 14, the ADAT channels halved, up to 96 kHz (read 2027-01-01). macOS ignores that limit and offers both at every rate. Setting the rate over USB behind Core Audio's back leaves the device unconfigured until it loses power. Its routing is in the device: which source feeds each output, each recording channel and each mixer input. It can be read and set from the Mac over USB while `usbaudiod` holds it, kept through a USB replug, and stored in the device so it survives a power cycle (tested 2026-12-22); the requests are in `cerebellum/src/focusrite.rs`. No factory reset is known. As found, it stored a routing someone had set for an ADAT expander, not the factory one. Its mixer gains read back 0 dB whatever they are, so they cannot be read. The two front-panel headphone sockets carry line outputs 7–8 and 9–10. Its monitor 2 output is dead: it sounds of crosstalk or bad audio where line 10, on the same signal, is clean, and its jack cannot be reached without taking out the whole board. Scarlett MixControl, Focusrite's software for it, does not run on macOS 26. |
| Powered speakers | Two Monkey Banana, on balanced leads. |
| Camera | Axis M3105-LVE outdoor mini dome, discontinued, firmware 6.15.2 (never updated). 115° × 64° field of view, up to 1920×1080. An 850 nm infrared illuminator reaching about 15 m, and a removable IR-cut filter. PoE class 2; IP66. MAC `ac:cc:8e:62:c1:35`; without a DHCP server it falls back to `192.168.0.90`. Factory reset: hold the control button while powering up, 15–30 s, until the status LED flashes amber; it comes back as `root`/`pass`. |

## Fixtures

| Fixture | Details |
|---|---|
| Ball | A Seeed Studio XIAO ESP32-C3 on a battery-powered angle grinder, running off the tool's 20 V 4 Ah pack: a relay switches the grinder, and a white and a blue 3 W power LED dim through AL8860 drivers. |
| HQ Power VDPLPS36B2 LED Pinspot PAR36 | One, very cheap RGB. Sold as a pinspot, it is a wash. Mode and address are DIP switches, not a menu — set the binary pattern from the datasheet. 3-channel RGB, or 5-channel adding a strobe and macros. Wired DMX. |
| UKing ZQ02015 moving heads | Four, cheap LED moving heads with a colour wheel, a gobo wheel (a rose among them) and an LED ring around the main lens of the head. Wired DMX. Address (`Addr`) and mode (`CHnd`) are set from the display menu. Front-panel settings live in each head and survive no reset: `rPAN` and `rTiL` `no`, or one head lands nowhere near the others; `Soud` `oFF`, because `on` makes the head the master of its DMX chain: with two heads at different addresses chained and no controller, the other head followed it at once (2026-12-22); how it drives the other head is not known. Teardowns of very similar heads show RDM support, so these may have it too; not tested. `bLnd`, what the head does when it loses its signal, offers black, hold, sound and auto: set to hold, so the head keeps its last look; auto starts the head's own program. Their motors are loud. The strobe band and the real pan and tilt travel are not measured. |
| JB Systems Space-4 laser | One. 8-channel mode. Needs its interlock plug fitted and the key turned on, or there is no output. Distrust the manual's DMX thresholds: keep channels in the 5–127 active band, out of the 0–4 dead zone. Wired DMX. |

## Cat Eyes

Two magic eye tubes on an ESP8266, from a kit apart from the board and the power.

| Device | Details |
|---|---|
| Tubes | Two 6E2 magic eye tubes, the side-view bar type sold as cat eyes, in 9-pin sockets. Each shows a level as a pair of green bars closing toward the centre. Heaters 6.3 V, 0.3 A each, wired in series across the 12.6 V rail. They show nothing for 15 to 30 seconds after power-on while the heaters warm up. |
| Driver board | Dual-channel 6E2 driver from the same kit. Per channel: terminals 1, 2, 3, 7 and 9 matching the tube's pin numbers, 7 and 9 linked on the board; an audio input, AC-coupled and then rectified, so it responds to the amplitude of an alternating signal and reads a steady level as no signal; it smooths over roughly a tenth of a second. Four trimmers, W1 to W4: the seller documents W3 and W4 as setting how far the display opens; W1 and W2 are assumed to be input sensitivity, not confirmed. |
| High-voltage supply | YH11068A boost converter, non-isolated, set to 250 V. Only its positive and common outputs are used. |
| 12.6 V rail | MP1584 buck converter module. At 12.6 V from 19.5 V it runs at about 65% duty, where its bootstrap supply is marginal at light load; it has been seen to sag until power-cycled. Whether it holds with the heaters as load is not known yet. |
| 5 V | LM7805C regulator from the 12.6 V rail, then a 1N5819 diode to the board's VIN, so USB power cannot back-feed the regulator. |
| Board | LoLin NodeMCU V3: ESP8266 on an ESP-12 module, CH340G USB serial. Each tube's pin through 10 kΩ to the driver board's audio input; two green LEDs, active high through 220 Ω. |
| Supply | A 19.5 V Dell laptop supply for now; the final supply is undecided. The rig's 38 V motor supply is above the MP1584's 30 V absolute maximum, so it would need a different buck converter. |

## Motion

| Device | Details |
|---|---|
| Closed-loop stepper | One NEMA 23 integrated closed-loop stepper, labelled "JD57 Series Closed Stepper Motor, Voltage: 24–36 VDC input"; the seller says 24–48 V and the manual 20–50 V. Runs at 38 V: powered at 38 V the driver shows green and no over-voltage (one red flash), measured 2026-11-07. Current is set at the factory, 4 A, with no switch for it. Enable: with EN+ on 3.3 V, EN− open holds the shaft (enabled) and EN− to ground frees it (disabled), so the EN opto lit disables the driver; an input draws 11.7 mA from 3.3 V with its − pin grounded; with no fault, the alarm output rests open; at 38 V and 800 steps a revolution, with the shaft free, it follows a ramp of 200,000 steps/s² to 12,000 steps a second (15 revolutions a second) without an alarm (all measured 2026-11-07). One 12-way 2.5 mm XH-type header, left to right: AL− AL+ EN− EN+ DR− DR+ PU− PU+ V− V− V+ V+, the power pins doubled. Six DIP switches: SW1–SW4 set the pulses per revolution, per the table on the body (1600 is ON, OFF, ON, ON); SW5 the direction (off counter-clockwise, on clockwise); SW6 is labelled 内部调试用，严禁打开, "internal debugging, do not switch on", and stays off. Set for Wrist: SW1–SW4 on the 400 row (the 800 row until 2026-11-12), SW5 so positive steps reel the wire in, found at commissioning. The only manual found, "JD57 Series Integrated Close-Loop Step Motor Manual (PULSE CONTROL)", is for a sibling revision whose SW6 sets the current and whose voltage range differs. From it: inputs 5–24 V at 7–16 mA; a pulse at least 2.5 µs high and 2.5 µs low; direction steady 5 µs before the pulse edge; 200 kHz at most. The alarm is an opto-isolated open collector, 30 V and 50 mA; it latches, and resets only when the pulses stop or the power is cycled, and a reset while pulses continue restarts the motor abruptly. No encoder output, no in-position output, no serial port: the alarm line is its only feedback. |
| Motor supply | An adjustable DC supply, 38–62 V; it goes no lower than 38 V. Feeds the closed-loop stepper at its minimum, 38 V, two volts over the stepper's label, which the stepper takes (above). Kept at its minimum: the stepper's own over-voltage limit for this revision is not known. Wired to the stepper through a 5 A fuse, with the 4700 µF / 50 V capacitor (below) across V+ and V− at the motor, fixed down rather than hanging from its leads, and both pins of each power pair connected. |
| Wrist's board | A NodeMCU (ESP8266) on 5 V from the cabinet's USB charger, ENA through an S8050. Powered and running no code, it leaves the stepper free; unpowered, it leaves the driver enabled and the shaft held under power (both tested 2026-11-07), so the motor's supply goes off before the board's. |
| Accelerometer | An ADXL345 breakout. |

## Controllers

| Device | Details |
|---|---|
| Wired gamepad | One, PS3-style, on a USB cable, with no brand name at all. Plain HID; the thumb reads it in preference to the others. Its controls are in its profile, `fixtures/Generic-Wired PS3 gamepad.qxi`. |
| Wireless gamepad | One, unbranded, cheap, on a ShenZhen ShanWan chipset, with a 2.4 GHz USB receiver. Its board has places for two rumble motors, with none fitted; the host can send it output, which may be the rumble command. The four LEDs are the pad's own. Its right stick is faulty: its X rests off centre towards the right and reaches less far left than right, in every mode; in the LED 1 state the stick does not respond, and pressing Home moves its X part of the way. The fault is the stick's X potentiometer, which needs replacing for the right stick to work; no spare has been found. Its controls and their faults are in its two profiles, one per identity of the receiver: `fixtures/ShanWan-PC PS3 Android.qxi` and `fixtures/ShanWan-XBOX 360 For Windows.qxi`. |
| Its receiver | The USB device; it stays on the bus with the pad off, reporting everything neutral. Plugged in, it is always `PC/PS3/Android`, `2563:0575`, plain HID. Holding Home six seconds re-enumerates it as `XBOX 360 For Windows`, `045e:028e`, and holding it again switches it back; it also comes back as `PC/PS3/Android` when it loses power. Range not measured; the link drops briefly even at a desk. |
| Its LEDs | All four blinking: no link. LED 1, after power-on: sticks report full scale only and the right thumb stick is likely dead. LED 1+2, after a short press of Home, which switches between the two: the thumb sticks are analog and the 4-way stick becomes the hat switch, which QLC+ does not see. |
| On macOS | The Games app opens on Home unless a program holds the pad open exclusively. Switching modes while a program has it open has panicked the kernel once (macOS 26.6.2); a dozen switches with the thumb holding it, on 2026-12-22, did not. |
| Borrowable gamepad | Not owned: one can be borrowed. Suza International 50G-RFXPG, wireless, with a USB receiver that has the ShanWan's first identity's ids and is told apart by its product string; the thumb reads either pad. Its sticks rest centred and reach full travel; no chattering buttons seen (2026-12-27). Its controls are in its profile, `fixtures/Suza International-50G-RFXPG.qxi`. |

## Tools

| Tool | Details |
|---|---|
| Multimeter | Fluke 177, a true-RMS digital multimeter. |

## Components

A partial list of a larger stock: parts are added here as they are looked for.

| Part | Details |
|---|---|
| Small-signal transistors, TO-92 | All bipolar, no MOSFETs among them. NPN: 2SC1815, 2SC945, S8050, MPSA42 (300 V), S9018 (RF), and one marked A93904, taken to be a 2N3904. PNP: 2N3906, 2SA1015, 2N5401 (150 V), S8550, S9015. Pinouts differ between types and makers; check with a multimeter's diode test before soldering. |
| Electrolytic capacitors | Mostly 16 V. A 4700 µF / 50 V (Jamicon `TLP478M050S1A5Q40L`, 22 × 40 mm) is on order for the motor's 38 V supply. |

## Stand-ins for rented gear

We have nothing compatible with the rented fixtures, which makes testing awkward. These stand
in:

| Rented | Owned stand-in |
|---|---|
| CLF Yara (washes) | HQ Power VDPLPS36B2 pinspot |
| CLF Poseidon Laser Beam XS (moving heads) | UKing ZQ02015 |

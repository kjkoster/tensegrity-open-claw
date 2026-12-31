#!/usr/bin/env python3
"""Writes `generated.h`, the facts the cateyes' firmware takes from the rig's source files.

    python3 -I generate.py <clockwork.dot> <clockwork.qxw> <cateyes.qxf> <generated.h>

Each fact is read from the one file that records it, and only what the firmware uses is read:

  clockwork.dot   the WiFi: SSID, passphrase, channel; the cateyes' address, the gateway and the
                  netmask; the port it listens on for sACN.
  clockwork.qxw   the sACN universe, the cateyes' DMX start address and the mode it is patched in.
  cateyes.qxf     that mode's channels, in order.

Fails, naming the file and what is wrong, rather than writing a header from a guess. The header
is git-ignored: it is rebuilt from these files on every build, so it is never edited by hand.
"""

import pathlib
import sys
import xml.etree.ElementTree as ET

# The dot's reader, in clockwork/. Put on the path by hand: run with -I, Python adds no directory
# of its own.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "clockwork"))
from dot import Dot, addresses, fail, listener, networks, parse_address  # noqa: E402

DEVICE = "cateyes"
SERVICE = "cateyes_firmware"
FIXTURE = "Cateyes"
# The channels the firmware drives, by their names in the definition.
CHANNELS = {"Left eye level": "EYE_LEFT", "Right eye level": "EYE_RIGHT"}


def read_dot(path):
    dot = Dot(path)
    nets = networks(dot)
    held = addresses(dot, DEVICE, nets)
    if len(held) != 1:
        fail(f"{path}: {DEVICE} should have one address, and has {len(held)}")
    (address, network), = held.values()
    if address is None:
        fail(f"{path}: {DEVICE}'s address is a lease; the firmware needs a fixed one")
    net = nets[network]
    for key in ("cidr", "ssid", "psk", "channel", "gateway"):
        if key not in net:
            fail(f"{path}: the {network} network has no {key}")
    # The 2.4 GHz channels the ESP8266 takes.
    if not net["channel"].isdigit() or not 1 <= int(net["channel"]) <= 13:
        fail(f"{path}: the {network} network's channel is {net['channel']!r}, not one of 1–13")
    # WPA2's passphrase length.
    if not 8 <= len(net["psk"]) <= 63:
        fail(f"{path}: the {network} network's psk is {len(net['psk'])} characters, not 8–63")
    _, sacn_port = listener(dot, nets, SERVICE, "sacn", network)
    return {
        "ssid": net["ssid"],
        "psk": net["psk"],
        "channel": int(net["channel"]),
        "address": address,
        "gateway": parse_address(dot, net["gateway"], f"the {network} network's gateway"),
        "netmask": net["cidr"].netmask,
        "sacn_port": sacn_port,
    }


QLC = "{http://www.qlcplus.org/Workspace}"

# The rig has one universe, as cortex-build reads it: the workspace's universe at 0-based index
# 0. Its number on the wire is the `universe` parameter of the E1.31 output patched to it.
UNIVERSE_INDEX = "0"


def read_workspace(path):
    root = ET.parse(path).getroot()
    params = root.find(
        f"{QLC}Engine/{QLC}InputOutputMap/{QLC}Universe[@ID='{UNIVERSE_INDEX}']"
        f"/{QLC}Output[@Plugin='E1.31']/{QLC}PluginParameters"
    )
    if params is None:
        fail(f"{path}: the universe at index {UNIVERSE_INDEX} has no E1.31 output")
    universe = params.get("universe", "").strip()
    if not universe.isdigit() or not 1 <= int(universe) <= 63999:
        fail(f"{path}: the E1.31 output's universe is {universe!r}, not one of the 1–63999 sACN allows")
    found = [f for f in root.iter(f"{QLC}Fixture") if f.findtext(f"{QLC}Name", "") == FIXTURE]
    if len(found) != 1:
        fail(f"{path}: {len(found)} fixtures named {FIXTURE}, not one")
    fixture, = found
    if fixture.findtext(f"{QLC}Universe", "").strip() != UNIVERSE_INDEX:
        fail(f"{path}: {FIXTURE} is patched to universe index {fixture.findtext(f'{QLC}Universe')!r}, not {UNIVERSE_INDEX}")
    address = fixture.findtext(f"{QLC}Address", "").strip()
    if not address.isdigit():
        fail(f"{path}: {FIXTURE}'s address is {address!r}, not a number")
    # QLC+ counts addresses from 0, DMX from 1.
    return {
        "universe": int(universe),
        "address": int(address) + 1,
        "manufacturer": fixture.findtext(f"{QLC}Manufacturer", ""),
        "model": fixture.findtext(f"{QLC}Model", ""),
        "mode": fixture.findtext(f"{QLC}Mode", ""),
    }


QXF = "{http://www.qlcplus.org/FixtureDefinition}"


def read_definition(path, patch):
    """Each channel the firmware drives, by its offset in the patched mode."""
    root = ET.parse(path).getroot()
    found = (root.findtext(f"{QXF}Manufacturer", ""), root.findtext(f"{QXF}Model", ""))
    if found != (patch["manufacturer"], patch["model"]):
        fail(f"{path} is {found[0]} {found[1]}, and the workspace patches {FIXTURE} as {patch['manufacturer']} {patch['model']}")
    mode = root.find(f"{QXF}Mode[@Name='{patch['mode']}']")
    if mode is None:
        fail(f"{path} has no mode {patch['mode']!r}, which the workspace patches {FIXTURE} in")
    offsets = {}
    entries = mode.findall(f"{QXF}Channel")
    for entry in entries:
        name = (entry.text or "").strip()
        if name not in CHANNELS:
            fail(f"{path}: mode {patch['mode']!r} has a channel {name!r} the firmware does not drive")
        number = entry.get("Number", "").strip()
        if not number.isdigit():
            fail(f"{path}: mode {patch['mode']!r}'s channel {name!r} has Number {entry.get('Number')!r}, not a number")
        offsets[CHANNELS[name]] = int(number)
    for name, constant in CHANNELS.items():
        if constant not in offsets:
            fail(f"{path}: mode {patch['mode']!r} has no channel {name!r}")
    if sorted(offsets.values()) != list(range(len(entries))):
        fail(f"{path}: mode {patch['mode']!r}'s channel numbers are {sorted(offsets.values())}, not 0 on without a gap")
    return offsets, len(entries)


def c_string(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def c_ip(address):
    return "{" + ", ".join(str(b) for b in address.packed) + "}"


def main(dot_path, qxw_path, qxf_path, out_path):
    net = read_dot(dot_path)
    patch = read_workspace(qxw_path)
    offsets, count = read_definition(qxf_path, patch)
    if patch["address"] + count - 1 > 512:
        fail(f"{qxw_path}: {FIXTURE} at {patch['address']} runs past slot 512")

    out = [
        "// Generated by generate.py from clockwork.dot, clockwork.qxw and cateyes.qxf.",
        "// Do not edit: it is rebuilt on every build, and git ignores it.",
        "#pragma once",
        "",
        "#include <stdint.h>",
        "",
        "namespace net {",
        "",
        "// The WiFi, from clockwork.dot's networks.",
        f"constexpr const char *WIFI_SSID = {c_string(net['ssid'])};",
        f"constexpr const char *WIFI_PSK = {c_string(net['psk'])};",
        f"constexpr uint8_t WIFI_CHANNEL = {net['channel']};",
        "",
        "// The cateyes' own address on it.",
        f"constexpr uint8_t ADDRESS[4] = {c_ip(net['address'])};",
        f"constexpr uint8_t GATEWAY[4] = {c_ip(net['gateway'])};",
        f"constexpr uint8_t NETMASK[4] = {c_ip(net['netmask'])};",
        "",
        "// The port the cateyes listen on for sACN.",
        f"constexpr uint16_t SACN_PORT = {net['sacn_port']};",
        "",
        "}  // namespace net",
        "",
        "namespace patch {",
        "",
        "// From clockwork.qxw: the universe its E1.31 output sends, and the cateyes' start address.",
        f"constexpr uint16_t SACN_UNIVERSE = {patch['universe']};",
        f"constexpr uint16_t DMX_ADDRESS = {patch['address']};",
        "",
        f"// From cateyes.qxf, the mode \"{patch['mode']}\": each channel's offset from DMX_ADDRESS.",
        f"constexpr uint8_t CHANNELS = {count};",
    ]
    for constant, offset in offsets.items():
        out.append(f"constexpr uint8_t {constant} = {offset};")
    out += ["", "}  // namespace patch", ""]
    with open(out_path, "w", encoding="utf-8") as f:
        f.write("\n".join(out) + "\n")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        fail(__doc__.strip().splitlines()[2].strip())
    main(*sys.argv[1:])

//! Probes the Focusrite Scarlett 18i20, first generation, over USB, to see how far macOS lets a
//! program in. Run on the Mac, with the Focusrite plugged in and nothing connected to it:
//!
//! ```text
//! cargo run --release -p cerebellum --example probe [-- persistence | check | restore | save | unsave]
//! ```
//!
//! With no argument, it reads: from listing the device, through its descriptors and its
//! controls, to claiming its interfaces as an audio driver would. Each step says what it tried
//! and what came back, and it goes on to the next whatever happened; it changes no setting.
//!
//! `persistence` tests whether the routing can be set, and what keeps it: it marks a few
//! channels with sources nothing would choose, reads them back, and asks for the USB cable to
//! be replugged and the power cycled, reading them after each. The routing it starts from is
//! kept in `target/`, for `check`, which reads the marks again later, after a night switched
//! off, and for `restore`, which writes the routing it started from back.
//!
//! `save` tests whether the routing can be stored in the device, to survive a power cycle: it
//! backs up all the output and recording routes as they are, which is the routing the device
//! comes up with, marks a few channels, sends the save request, and asks for the power to be
//! cycled. `unsave` writes the backed-up routing again and saves it, so the device comes up
//! as it did before the test. The save request is the one in the header comment of Linux's
//! `mixer_scarlett.c`, reverse engineered on an 18i6 and never confirmed on an 18i20: a memory
//! request to the mixer unit, which writes the device's flash. Each save wears it a little.
//!
//! The routers are addressed as Linux's driver for the first generation does
//! (`sound/usb/mixer_scarlett.c`), as remembered: unit 51 routes the outputs and unit 52 the
//! recording channels, each channel through control 0 at its index; a source is -1 for off,
//! then playback 1 to 20 from 0.

use nusb::descriptors::{InterfaceDescriptor, language_id::US_ENGLISH};
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient};
use nusb::{Device, MaybeFuture};
use std::io::BufRead;
use std::num::NonZeroU8;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FOCUSRITE: u16 = 0x1235;
const SCARLETT_18I20_GEN1: u16 = 0x800c;
const TIMEOUT: Duration = Duration::from_millis(500);

/// Audio class codes.
const CLASS_AUDIO: u8 = 1;
const SUBCLASS_CONTROL: u8 = 1;
const SUBCLASS_STREAMING: u8 = 2;
const PROTOCOL_UAC2: u8 = 0x20;
const CS_INTERFACE: u8 = 0x24;
/// Audio class 2 requests: the current value, and the range it may take.
const CUR: u8 = 0x01;
const RANGE: u8 = 0x02;

/// The routers, as unit and control, and the channels the persistence test marks: analog
/// outputs 9 and 10, which are headphones 2, and recording channels 17 and 18, as indexes.
const OUTPUT_ROUTER: (u8, u8) = (51, 0x00);
const RECORDING_ROUTER: (u8, u8) = (52, 0x00);
const ANALOG_OUTPUTS: usize = 10;
/// Each marked channel: its router, its index, its name, and two marks, of which it gets the
/// first it does not already have. Outputs 9 and 10 get high playback channels, which nothing
/// would route there; recording 17 and 18 get playback 1 and 2, or 3 and 4: the loopback that
/// would hand the computer's own playback back to it.
const MARKS: [((u8, u8), u8, &str, [i16; 2]); 4] = [
    (OUTPUT_ROUTER, 8, "output 9 (line 9, headphones 2 L)", [19, 17]),
    (OUTPUT_ROUTER, 9, "output 10 (line 10, headphones 2 R)", [18, 16]),
    (RECORDING_ROUTER, 16, "recording 17", [0, 2]),
    (RECORDING_ROUTER, 17, "recording 18", [1, 3]),
];
/// How long the Focusrite has to come back on the bus after it is replugged or powered up.
const BACK_WITHIN: Duration = Duration::from_secs(60);

/// Every route the routers hold: the device's outputs and its recording channels.
const OUTPUTS: u8 = 20;
const RECORDING_CHANNELS: u8 = 18;
/// Saving the settings to the device's flash: an audio class 2 memory request to the mixer
/// unit, with a fixed value and one fixed byte.
const MEM: u8 = 0x03;
const MIXER_UNIT: u8 = 60;
const SAVE_VALUE: u16 = 0x005a;
const SAVE_DATA: [u8; 1] = [0xa5];

fn main() {
    match std::env::args().nth(1).as_deref() {
        None => probe(),
        Some("persistence") => persistence(),
        Some("check") => check(),
        Some("restore") => restore(),
        Some("save") => save_test(),
        Some("unsave") => unsave(),
        Some(other) => panic!("no such step {other:?}: give none, persistence, check, restore, save or unsave"),
    }
}

fn probe() {
    println!("== 1. Looking for the Scarlett 18i20 ({FOCUSRITE:04x}:{SCARLETT_18I20_GEN1:04x})");
    let devices = match nusb::list_devices().wait() {
        Ok(devices) => devices,
        Err(e) => {
            println!("   cannot list USB devices: {e}");
            return;
        }
    };
    let Some(info) = devices
        .into_iter()
        .find(|d| d.vendor_id() == FOCUSRITE && d.product_id() == SCARLETT_18I20_GEN1)
    else {
        println!("   not on the bus");
        return;
    };
    println!(
        "   found: {:?} / {:?}, USB {:x}.{:02x}, device version {:04x}, speed {:?}",
        info.manufacturer_string(),
        info.product_string(),
        info.usb_version() >> 8,
        info.usb_version() & 0xff,
        info.device_version(),
        info.speed(),
    );
    for interface in info.interfaces() {
        println!(
            "   interface {}: class {} subclass {} protocol {:#04x} {:?}",
            interface.interface_number(),
            interface.class(),
            interface.subclass(),
            interface.protocol(),
            interface.interface_string(),
        );
    }

    println!("\n== 2. Opening the device, without claiming any interface");
    let device = match info.open().wait() {
        Ok(device) => {
            println!("   opened");
            device
        }
        Err(e) => {
            println!("   cannot open it: {e}");
            return;
        }
    };
    let descriptor = device.device_descriptor();
    println!(
        "   device descriptor: class {} subclass {} protocol {}, {} configuration(s)",
        descriptor.class(),
        descriptor.subclass(),
        descriptor.protocol(),
        descriptor.num_configurations(),
    );
    for (what, index) in [
        ("manufacturer", descriptor.manufacturer_string_index()),
        ("product", descriptor.product_string_index()),
        ("serial number", descriptor.serial_number_string_index()),
    ] {
        match index {
            Some(index) => match device.get_string_descriptor(index, US_ENGLISH, TIMEOUT).wait() {
                Ok(text) => println!("   {what}: {text:?}"),
                Err(e) => println!("   {what}: cannot read string {index}: {e}"),
            },
            None => println!("   {what}: none"),
        }
    }

    println!("\n== 3. Descriptors of the active configuration");
    let configuration = match device.active_configuration() {
        Ok(configuration) => configuration,
        Err(e) => {
            println!("   no active configuration: {e}");
            return;
        }
    };
    println!(
        "   configuration {}: {} interface(s), attributes {:#04x}, {} mA",
        configuration.configuration_value(),
        configuration.num_interfaces(),
        configuration.attributes(),
        u32::from(configuration.max_power()) * 2,
    );
    // The audio control interfaces' units, as (interface, protocol, subtype, entity id).
    let mut units: Vec<(u8, u8, u8, u8)> = Vec::new();
    for alt in configuration.interface_alt_settings() {
        print_interface(&alt);
        if alt.class() == CLASS_AUDIO && alt.subclass() == SUBCLASS_CONTROL {
            for d in alt.descriptors().filter(|d| d.descriptor_type() == CS_INTERFACE) {
                let bytes = d.as_bytes();
                if bytes.len() >= 4 && bytes[2] >= 0x02 {
                    units.push((alt.interface_number(), alt.protocol(), bytes[2], bytes[3]));
                }
            }
        }
    }

    println!("\n== 4. Reading the audio controls: read-only requests, nothing is set");
    for &(interface, protocol, subtype, id) in &units {
        if protocol != PROTOCOL_UAC2 {
            println!("   interface {interface} is audio class 1; its controls are not read here");
            continue;
        }
        // Each unit's first control: a clock's sample rate, a selector's input, a mixer's
        // first crossing, a feature unit's master mute and volume, an extension unit's switch.
        let reads: &[(&str, u8, u8, u16)] = match subtype {
            0x0a => &[("sample rate", 0x01, 0, 4)],
            0x0b => &[("clock selector", 0x01, 0, 1)],
            0x05 => &[("selector", 0x01, 0, 1)],
            0x04 => &[("mixer control 0", 0x01, 0, 2)],
            0x06 => &[("master mute", 0x01, 0, 1), ("master volume", 0x02, 0, 2)],
            0x09 => &[("enable", 0x01, 0, 1)],
            _ => &[],
        };
        for &(what, selector, channel, length) in reads {
            for (request, name) in [(CUR, "current"), (RANGE, "range")] {
                // A range comes as a count and then (min, max, step) triples.
                let length = if request == RANGE { 2 + 3 * length } else { length };
                let result = device
                    .control_in(
                        ControlIn {
                            control_type: ControlType::Class,
                            recipient: Recipient::Interface,
                            request,
                            value: u16::from(selector) << 8 | u16::from(channel),
                            index: u16::from(id) << 8 | u16::from(interface),
                            length,
                        },
                        TIMEOUT,
                    )
                    .wait();
                match result {
                    Ok(data) => println!("   {} {id}, {what}, {name}: {}", unit_name(protocol, subtype), hex(&data)),
                    Err(e) => println!("   {} {id}, {what}, {name}: {e}", unit_name(protocol, subtype)),
                }
            }
        }
    }

    println!("\n== 5. Claiming each interface, as an audio driver would");
    for number in 0..configuration.num_interfaces() {
        match device.claim_interface(number).wait() {
            Ok(interface) => {
                println!("   interface {number}: claimed");
                // The recording stream's working setting is its first alternate after zero,
                // which is silent; asking for it is what starts a stream.
                let streaming_in = configuration.interface_alt_settings().any(|alt| {
                    alt.interface_number() == number
                        && alt.class() == CLASS_AUDIO
                        && alt.subclass() == SUBCLASS_STREAMING
                        && alt.endpoints().any(|e| e.address() & 0x80 != 0)
                });
                if streaming_in {
                    println!("\n== 6. Setting interface {number}, the recording stream, to alternate setting 1");
                    match interface.set_alt_setting(1).wait() {
                        Ok(()) => {
                            println!("   set; back to alternate setting 0");
                            match interface.set_alt_setting(0).wait() {
                                Ok(()) => println!("   back"),
                                Err(e) => println!("   cannot go back: {e}"),
                            }
                        }
                        Err(e) => println!("   cannot set it: {e}"),
                    }
                }
                match interface.release().wait() {
                    Ok(()) => println!("   interface {number}: released"),
                    Err(e) => println!("   interface {number}: cannot release it: {e}"),
                }
            }
            Err(e) => println!("   interface {number}: cannot claim it: {e}"),
        }
    }
}

/// Marks a few channels, then reads them after a USB replug and after a power cycle.
fn persistence() {
    let device = open_focusrite();

    println!("== 1. The routing as it is");
    let mut originals: Vec<((u8, u8), u8, i16)> = Vec::new();
    for index in 0..ANALOG_OUTPUTS as u8 {
        let value = read_route(&device, OUTPUT_ROUTER, index).unwrap_or_else(|e| panic!("{e}"));
        println!("   output {:>2}: source {value}", index + 1);
        originals.push((OUTPUT_ROUTER, index, value));
    }
    for &(router, index, name, _) in &MARKS {
        if router == RECORDING_ROUTER {
            let value = read_route(&device, router, index).unwrap_or_else(|e| panic!("{e}"));
            println!("   {name}: source {value}");
            originals.push((router, index, value));
        }
    }
    save_originals(&originals);
    let marks = choose_marks(&originals);

    println!("\n== 2. Setting the marks, and reading them back");
    let written = set_marks(&device, &marks);
    if written == 0 {
        println!("\n   None of the marks took: the routing cannot be set this way, so there is no persistence to test.");
        return;
    }
    drop(device);

    prompt("Unplug the Focusrite's USB cable, wait five seconds, and plug it back in.");
    let device = wait_for_focusrite();
    report(&device, "after a USB replug", &marks);
    drop(device);

    prompt("Switch the Focusrite off at its power switch, wait ten seconds, and switch it on again.");
    let device = wait_for_focusrite();
    report(&device, "after a power cycle", &marks);

    println!(
        "\nTo see whether the marks last a night switched off, run this again tomorrow with `check`.\n\
         To put the routing back as it was, run it with `restore`."
    );
}

/// Each marked channel's mark: the first of its two it does not have now. Kept for `check`.
fn choose_marks(now: &[((u8, u8), u8, i16)]) -> Vec<Mark> {
    let marks: Vec<Mark> = MARKS
        .iter()
        .map(|&(router, index, name, candidates)| {
            let current = now.iter().find(|&&(r, i, _)| (r, i) == (router, index)).map(|&(_, _, v)| v);
            let mark = candidates
                .into_iter()
                .find(|&candidate| Some(candidate) != current)
                .unwrap_or_else(|| panic!("{name} has both its marks at once, which cannot be"));
            (router, index, name, mark)
        })
        .collect();
    save_marks(&marks);
    marks
}

/// Sets each mark, and reads them back; how many took.
fn set_marks(device: &Device, marks: &[Mark]) -> usize {
    for &(router, index, name, mark) in marks {
        match write_route(device, router, index, mark) {
            Ok(()) => println!("   {name}: set to {mark}"),
            Err(e) => println!("   {name}: cannot set it: {e}"),
        }
    }
    report(device, "just set", marks)
}

/// Backs up the routing, marks a few channels, saves to the device, and reads the marks after
/// a power cycle.
fn save_test() {
    let device = open_focusrite();

    println!("== 1. Backing up the routing the device comes up with");
    let path = stored_path();
    let routes = if path.exists() {
        println!("   already backed up in {}, from an earlier test; left as it is", path.display());
        load_routes(&path)
    } else {
        let routes = read_all_routes(&device);
        write_routes_file(&path, &routes);
        println!("   {} routes kept in {}", routes.len(), path.display());
        routes
    };
    let now = read_all_routes(&device);
    if now != routes {
        println!(
            "   The routing now is not the one backed up: the device has been changed since it was last\n   \
             powered up, or an earlier test stored something. The backup is what `unsave` puts back."
        );
    }

    println!("\n== 2. Setting the marks, and reading them back");
    let marks = choose_marks(&now);
    if set_marks(&device, &marks) == 0 {
        println!("\n   None of the marks took, so there is nothing to save.");
        return;
    }

    println!("\n== 3. Saving the settings to the device");
    match save_to_device(&device) {
        Ok(()) => println!("   the device took the request"),
        Err(e) => {
            println!("   the device refused it: {e}");
            println!("   Switch it off and on again to drop the marks; nothing was stored.");
            return;
        }
    }
    report(&device, "after saving", &marks);
    drop(device);

    prompt("Switch the Focusrite off at its power switch, wait ten seconds, and switch it on again.");
    let device = wait_for_focusrite();
    let kept = report(&device, "after a power cycle", &marks);
    if kept == marks.len() {
        println!("\nThe save works: the marks survived the power cycle. Run `unsave` to store the routing from before the test again.");
    } else if kept == 0 {
        println!("\nThe save did not store the routing: the device came up without the marks.");
    } else {
        println!("\nSome marks survived and some did not; see above.");
    }
}

/// Writes the backed-up routing, and saves it, so the device comes up as before the test.
fn unsave() {
    let device = open_focusrite();
    let path = stored_path();
    let routes = load_routes(&path);
    println!("== Writing the {} routes in {} back", routes.len(), path.display());
    let mut failed = 0;
    for &(router, index, value) in &routes {
        if let Err(e) = write_route(&device, router, index, value) {
            println!("   {e}");
            failed += 1;
        }
    }
    let now = read_all_routes(&device);
    if failed > 0 || now != routes {
        println!("   The routing did not go back as backed up, so it is not saved. Nothing was stored.");
        return;
    }
    println!("   all back, as read again");
    match save_to_device(&device) {
        Ok(()) => println!("   saved to the device"),
        Err(e) => {
            println!("   the device refused the save: {e}");
            return;
        }
    }
    drop(device);
    prompt("Switch the Focusrite off at its power switch, wait ten seconds, and switch it on again.");
    let device = wait_for_focusrite();
    if read_all_routes(&device) == routes {
        println!("\nThe device comes up with the routing from before the test again.");
    } else {
        println!("\nThe device does not come up with the routing from before the test; compare with {}.", path.display());
    }
}

/// Every output and recording route, as router, index and source.
fn read_all_routes(device: &Device) -> Vec<((u8, u8), u8, i16)> {
    let mut routes = Vec::new();
    for (router, count) in [(OUTPUT_ROUTER, OUTPUTS), (RECORDING_ROUTER, RECORDING_CHANNELS)] {
        for index in 0..count {
            let value = read_route(device, router, index).unwrap_or_else(|e| panic!("{e}"));
            routes.push((router, index, value));
        }
    }
    routes
}

/// Asks the device to store its settings in its flash.
fn save_to_device(device: &Device) -> Result<(), String> {
    device
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: MEM,
                value: SAVE_VALUE,
                index: u16::from(MIXER_UNIT) << 8,
                data: &SAVE_DATA,
            },
            TIMEOUT,
        )
        .wait()
        .map_err(|e| format!("saving to the device: {e}"))
}

/// Reads the marks again, later.
fn check() {
    let device = open_focusrite();
    report(&device, "now", &load_marks());
}

/// Writes the routing the persistence test started from back.
fn restore() {
    let device = open_focusrite();
    for (router, index, value) in load_routes(&originals_path()) {
        let (unit, _) = router;
        match write_route(&device, router, index, value) {
            Ok(()) => println!("   unit {unit} channel {}: back to {value}", index + 1),
            Err(e) => println!("   unit {unit} channel {}: cannot set it back: {e}", index + 1),
        }
    }
    report(&device, "after restoring", &load_marks());
}

/// A marked channel: its router, its index, its name, and the mark it was given.
type Mark = ((u8, u8), u8, &'static str, i16);

/// Reads each marked channel and says whether it has its mark; how many do.
fn report(device: &Device, when: &str, marks: &[Mark]) -> usize {
    println!("\n   The marks, {when}:");
    let mut kept = 0;
    for &(router, index, name, mark) in marks {
        match read_route(device, router, index) {
            Ok(value) if value == mark => {
                kept += 1;
                println!("     {name}: {value}, the mark");
            }
            Ok(value) => println!("     {name}: {value}, not the mark {mark}"),
            Err(e) => println!("     {name}: cannot read it: {e}"),
        }
    }
    kept
}

/// One router channel's source.
fn read_route(device: &Device, (unit, control): (u8, u8), index: u8) -> Result<i16, String> {
    let data = device
        .control_in(
            ControlIn {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: CUR,
                value: u16::from(control) << 8 | u16::from(index),
                index: u16::from(unit) << 8,
                length: 2,
            },
            TIMEOUT,
        )
        .wait()
        .map_err(|e| format!("reading unit {unit} channel {}: {e}", index + 1))?;
    match data.as_slice() {
        &[low, high] => Ok(i16::from_le_bytes([low, high])),
        &[byte] => Ok(i16::from(byte as i8)),
        _ => Err(format!("unit {unit} channel {} came as {} byte(s): {data:02x?}", index + 1, data.len())),
    }
}

/// Sets one router channel's source: the one request here that changes anything.
fn write_route(device: &Device, (unit, control): (u8, u8), index: u8, value: i16) -> Result<(), String> {
    device
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: CUR,
                value: u16::from(control) << 8 | u16::from(index),
                index: u16::from(unit) << 8,
                data: &value.to_le_bytes(),
            },
            TIMEOUT,
        )
        .wait()
        .map_err(|e| format!("setting unit {unit} channel {}: {e}", index + 1))
}

/// The Focusrite, opened without claiming anything.
fn open_focusrite() -> Device {
    let devices = nusb::list_devices().wait().unwrap_or_else(|e| panic!("cannot list USB devices: {e}"));
    let info = devices
        .into_iter()
        .find(|d| d.vendor_id() == FOCUSRITE && d.product_id() == SCARLETT_18I20_GEN1)
        .unwrap_or_else(|| panic!("no Scarlett 18i20 ({FOCUSRITE:04x}:{SCARLETT_18I20_GEN1:04x}) on the bus"));
    info.open().wait().unwrap_or_else(|e| panic!("cannot open the Scarlett 18i20: {e}"))
}

/// Waits for the Focusrite to come back on the bus, then opens it.
fn wait_for_focusrite() -> Device {
    println!("   waiting for it on the bus");
    let since = Instant::now();
    loop {
        let devices = nusb::list_devices().wait().unwrap_or_else(|e| panic!("cannot list USB devices: {e}"));
        if let Some(info) = devices
            .into_iter()
            .find(|d| d.vendor_id() == FOCUSRITE && d.product_id() == SCARLETT_18I20_GEN1)
        {
            // Give macOS's audio service a moment to take it up again before asking anything.
            std::thread::sleep(Duration::from_secs(2));
            return info.open().wait().unwrap_or_else(|e| panic!("cannot open the Scarlett 18i20: {e}"));
        }
        assert!(since.elapsed() < BACK_WITHIN, "the Scarlett 18i20 did not come back within {BACK_WITHIN:?}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Asks for something to be done by hand, and waits for Enter.
fn prompt(what: &str) {
    println!("\n>> {what}\n   Then press Enter.");
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .unwrap_or_else(|e| panic!("cannot read the Enter: {e}"));
}

/// Where the routing the first test started from is kept: one channel a line, as unit,
/// control, index and value. A later test does not overwrite it: by then the channels hold
/// marks, not the routing to restore.
fn originals_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/focusrite-routing-before-test.txt")
}

/// Where the marks the last test set are kept: one a line, as their place in `MARKS` and the
/// mark.
fn marks_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/focusrite-routing-marks.txt")
}

/// Where the save test backs up every route the device comes up with, in the same form.
fn stored_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/focusrite-routing-stored.txt")
}

fn save_originals(originals: &[((u8, u8), u8, i16)]) {
    let path = originals_path();
    if path.exists() {
        println!("   the routing to restore is already in {}, from an earlier test; left as it is", path.display());
        return;
    }
    write_routes_file(&path, originals);
    println!("   kept in {}", path.display());
}

/// Routes, one a line, as unit, control, index and value.
fn write_routes_file(path: &std::path::Path, routes: &[((u8, u8), u8, i16)]) {
    let text: String = routes
        .iter()
        .map(|&((unit, control), index, value)| format!("{unit} {control} {index} {value}\n"))
        .collect();
    std::fs::write(path, text).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn load_routes(path: &std::path::Path) -> Vec<((u8, u8), u8, i16)> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    text.lines()
        .map(|line| {
            let fields: Vec<i32> = line
                .split_whitespace()
                .map(|f| f.parse().unwrap_or_else(|e| panic!("{}: {line:?}: {e}", path.display())))
                .collect();
            let &[unit, control, index, value] = fields.as_slice() else {
                panic!("{}: {line:?} is not unit, control, index and value", path.display());
            };
            let byte = |n: i32, what: &str| {
                u8::try_from(n).unwrap_or_else(|_| panic!("{}: {line:?}: {what} {n} is not a byte", path.display()))
            };
            let value = i16::try_from(value)
                .unwrap_or_else(|_| panic!("{}: {line:?}: {value} is not a source", path.display()));
            ((byte(unit, "unit"), byte(control, "control")), byte(index, "index"), value)
        })
        .collect()
}

fn save_marks(marks: &[Mark]) {
    let path = marks_path();
    let text: String = marks
        .iter()
        .map(|&(router, index, _, mark)| {
            let place = MARKS
                .iter()
                .position(|&(r, i, _, _)| (r, i) == (router, index))
                .expect("a mark is one of MARKS");
            format!("{place} {mark}\n")
        })
        .collect();
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn load_marks() -> Vec<Mark> {
    let path = marks_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}, which `persistence` writes: {e}", path.display()));
    text.lines()
        .map(|line| {
            let fields: Vec<i32> = line
                .split_whitespace()
                .map(|f| f.parse().unwrap_or_else(|e| panic!("{}: {line:?}: {e}", path.display())))
                .collect();
            let &[place, mark] = fields.as_slice() else {
                panic!("{}: {line:?} is not a place and a mark", path.display());
            };
            let &(router, index, name, _) = MARKS
                .get(place as usize)
                .unwrap_or_else(|| panic!("{}: there is no mark {place}", path.display()));
            (router, index, name, mark as i16)
        })
        .collect()
}

fn print_interface(alt: &InterfaceDescriptor) {
    println!(
        "\n   interface {} alternate {}: class {} subclass {} protocol {:#04x}, {} endpoint(s){}",
        alt.interface_number(),
        alt.alternate_setting(),
        alt.class(),
        alt.subclass(),
        alt.protocol(),
        alt.num_endpoints(),
        alt.string_index().map(|i: NonZeroU8| format!(", string {i}")).unwrap_or_default(),
    );
    for d in alt.descriptors() {
        let bytes = d.as_bytes();
        if d.descriptor_type() == CS_INTERFACE && bytes.len() >= 3 {
            let name = if alt.subclass() == SUBCLASS_CONTROL {
                unit_name(alt.protocol(), bytes[2])
            } else {
                "streaming"
            };
            let id = if bytes[2] >= 0x02 && bytes.len() >= 4 && alt.subclass() == SUBCLASS_CONTROL {
                format!(" id {}", bytes[3])
            } else {
                String::new()
            };
            println!("     {name}{id}: {}", hex(bytes));
        } else if d.descriptor_type() != 0x04 {
            println!("     descriptor type {:#04x}: {}", d.descriptor_type(), hex(bytes));
        }
    }
    for endpoint in alt.endpoints() {
        println!(
            "     endpoint {:#04x}: {:?} {:?}, max packet {}, interval {}",
            endpoint.address(),
            endpoint.direction(),
            endpoint.transfer_type(),
            endpoint.max_packet_size(),
            endpoint.interval(),
        );
    }
}

/// What an audio control descriptor's subtype is, in audio class 2 or 1.
fn unit_name(protocol: u8, subtype: u8) -> &'static str {
    if protocol == PROTOCOL_UAC2 {
        match subtype {
            0x01 => "header",
            0x02 => "input terminal",
            0x03 => "output terminal",
            0x04 => "mixer unit",
            0x05 => "selector unit",
            0x06 => "feature unit",
            0x07 => "effect unit",
            0x08 => "processing unit",
            0x09 => "extension unit",
            0x0a => "clock source",
            0x0b => "clock selector",
            0x0c => "clock multiplier",
            0x0d => "sample rate converter",
            _ => "unknown",
        }
    } else {
        match subtype {
            0x01 => "header",
            0x02 => "input terminal",
            0x03 => "output terminal",
            0x04 => "mixer unit",
            0x05 => "selector unit",
            0x06 => "feature unit",
            0x07 => "processing unit",
            0x08 => "extension unit",
            _ => "unknown",
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

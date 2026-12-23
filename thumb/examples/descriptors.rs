//! Examines all the gamepad's receiver tells a host about itself, in whichever identity it is
//! in, to find what the thumb does not use: controls its reports have room for, reports the
//! host can send, such as rumble, and anything vendor-specific.
//!
//!   cargo run -p thumb --example descriptors              the descriptors, decoded
//!   cargo run -p thumb --example descriptors -- listen    every report for a minute, with
//!                                                         the bytes that changed
//!   cargo run -p thumb --example descriptors -- features  asks for every feature report
//!
//! Nothing else may hold the pad: cerebellum opens it exclusively. While listening, leave the
//! sticks alone, as their wobble changes a byte in every report.
//!
//! A PS3 asks for feature reports to start its pads, so asking for all of them may change how
//! the receiver behaves; unplug it afterwards to start it over.

use std::collections::BTreeMap;
use std::num::NonZeroU8;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
use nusb::MaybeFuture;
use nusb::transfer::{ControlIn, ControlType, Recipient};

/// The receiver's two identities: as it comes up, and after Home is held six seconds.
const IDENTITIES: [(u16, u16, &str); 2] = [(0x2563, 0x0575, "PS3"), (0x045e, 0x028e, "Xbox")];
/// How long one descriptor request may take.
const TIMEOUT: Duration = Duration::from_millis(500);
const US_ENGLISH: u16 = 0x0409;
const GET_DESCRIPTOR: u8 = 0x06;
const HID_CLASS: u8 = 0x03;
const HID_DESCRIPTOR: u8 = 0x21;
const REPORT_DESCRIPTOR: u8 = 0x22;
/// The string index Windows asks for to learn whether a device has Microsoft OS descriptors.
const MICROSOFT_OS_STRING: u8 = 0xee;
const LISTEN_FOR: Duration = Duration::from_secs(60);
/// How long one read waits while listening, before going on to the next interface.
const READ_WAIT_MS: i32 = 5;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => describe(),
        ["listen"] => listen(),
        ["features"] => features(),
        _ => panic!("descriptors: usage: descriptors [listen | features]"),
    }
}

fn identity(vendor: u16, product: u16) -> Option<&'static str> {
    IDENTITIES.iter().find(|&&(v, p, _)| (v, p) == (vendor, product)).map(|&(_, _, name)| name)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// The descriptors as the receiver sends them, then the report descriptors as macOS hands
/// them to HID programs, which for the Xbox identity may be macOS's own.
fn describe() {
    let devices: Vec<_> = nusb::list_devices()
        .wait()
        .expect("descriptors: listing USB devices")
        .filter(|info| identity(info.vendor_id(), info.product_id()).is_some())
        .collect();
    assert!(!devices.is_empty(), "descriptors: the receiver is not plugged in, under either identity");

    let mut own: Vec<Vec<u8>> = Vec::new();
    for info in devices {
        let name = identity(info.vendor_id(), info.product_id()).expect("descriptors: filtered on identity");
        println!("{name} identity, {:04x}:{:04x}\n", info.vendor_id(), info.product_id());
        let device = info.open().wait().expect("descriptors: opening the receiver");
        device_descriptor(&device);
        strings(&device);
        for config in device.configurations() {
            own.extend(configuration(&device, &config));
        }
    }

    println!("As macOS hands it to HID programs\n");
    let api = HidApi::new().expect("descriptors: starting hidapi");
    let mut found = false;
    for info in api.device_list().filter(|info| identity(info.vendor_id(), info.product_id()).is_some()) {
        found = true;
        println!(
            "  interface {}, usage page {:#06x}, usage {:#06x}, {:?}",
            info.interface_number(),
            info.usage_page(),
            info.usage(),
            info.product_string()
        );
        let device = api.open_path(info.path()).expect("descriptors: opening the receiver as HID");
        let mut buffer = [0u8; 4096];
        let len = device.get_report_descriptor(&mut buffer).expect("descriptors: reading the report descriptor through hidapi");
        let descriptor = &buffer[..len];
        if own.iter().any(|d| d == descriptor) {
            println!("  report descriptor: the same as the receiver's own, above\n");
        } else {
            println!("  report descriptor: not the receiver's own, {len} bytes");
            report_descriptor(descriptor);
        }
    }
    assert!(found, "descriptors: hidapi does not see the receiver, under either identity");
}

fn device_descriptor(device: &nusb::Device) {
    let d = device.device_descriptor();
    println!("  USB {:#06x}, class {:#04x}, subclass {:#04x}, protocol {:#04x}", d.usb_version(), d.class(), d.subclass(), d.protocol());
    println!(
        "  device version {:#06x}, control packets {} bytes, {} configuration(s)",
        d.device_version(),
        d.max_packet_size_0(),
        d.num_configurations()
    );
    println!(
        "  string indices: manufacturer {:?}, product {:?}, serial {:?}\n",
        d.manufacturer_string_index(),
        d.product_string_index(),
        d.serial_number_string_index()
    );
}

/// Every string the receiver answers for, not only those its descriptors point at.
fn strings(device: &nusb::Device) {
    let languages: Vec<u16> = device
        .get_string_descriptor_supported_languages(TIMEOUT)
        .wait()
        .expect("descriptors: reading the string languages")
        .collect();
    println!("  string languages: {}", languages.iter().map(|l| format!("{l:#06x}")).collect::<Vec<_>>().join(", "));
    let mut unanswered = 0;
    for index in 1..=u8::MAX {
        let at = NonZeroU8::new(index).expect("descriptors: string indices start at 1");
        match device.get_string_descriptor(at, US_ENGLISH, TIMEOUT).wait() {
            Ok(string) => {
                let note = if index == MICROSOFT_OS_STRING { "  (the Microsoft OS descriptor Windows asks for)" } else { "" };
                println!("  string {index:#04x}: {string:?}{note}");
            }
            Err(_) => unanswered += 1,
        }
    }
    println!("  {unanswered} other string indices unanswered\n");
}

/// Prints a configuration's descriptors and returns the report descriptors of its HID
/// interfaces.
fn configuration(device: &nusb::Device, config: &nusb::descriptors::ConfigurationDescriptor) -> Vec<Vec<u8>> {
    println!(
        "  configuration {}: attributes {:#04x}, up to {} mA, string {:?}",
        config.configuration_value(),
        config.attributes(),
        u32::from(config.max_power()) * 2,
        config.string_index()
    );
    let mut reports = Vec::new();
    // The interface the descriptors that follow belong to: its number and class.
    let mut interface: Option<(u8, u8)> = None;
    for d in config.descriptors() {
        match d.descriptor_type() {
            0x02 => {}
            0x04 => {
                assert!(d.len() >= 9, "descriptors: an interface descriptor of {} bytes", d.len());
                interface = Some((d[2], d[5]));
                println!(
                    "\n  interface {}, alternate {}: class {:#04x}, subclass {:#04x}, protocol {:#04x}, {} endpoint(s), string {}",
                    d[2], d[3], d[5], d[6], d[7], d[4], d[8]
                );
            }
            0x05 => {
                assert!(d.len() >= 7, "descriptors: an endpoint descriptor of {} bytes", d.len());
                let direction = if d[2] & 0x80 != 0 { "in, to the host" } else { "out, from the host" };
                let kind = ["control", "isochronous", "bulk", "interrupt"][usize::from(d[3] & 0x03)];
                println!(
                    "    endpoint {:#04x}: {kind}, {direction}, {} bytes, every {} ms",
                    d[2],
                    u16::from_le_bytes([d[4], d[5]]),
                    d[6]
                );
            }
            HID_DESCRIPTOR if interface.is_some_and(|(_, class)| class == HID_CLASS) => {
                let (number, _) = interface.expect("descriptors: checked above");
                assert!(d.len() >= 6, "descriptors: a HID descriptor of {} bytes", d.len());
                println!("    HID {:#06x}, country {}", u16::from_le_bytes([d[2], d[3]]), d[4]);
                for child in d[6..].chunks(3) {
                    assert!(child.len() == 3, "descriptors: a HID descriptor ending inside an entry: {}", hex(&d));
                    let length = u16::from_le_bytes([child[1], child[2]]);
                    println!("    descriptor type {:#04x}, {length} bytes", child[0]);
                    if child[0] == REPORT_DESCRIPTOR {
                        let descriptor = device
                            .control_in(
                                ControlIn {
                                    control_type: ControlType::Standard,
                                    recipient: Recipient::Interface,
                                    request: GET_DESCRIPTOR,
                                    value: u16::from(REPORT_DESCRIPTOR) << 8,
                                    index: u16::from(number),
                                    length,
                                },
                                TIMEOUT,
                            )
                            .wait()
                            .expect("descriptors: reading the report descriptor from the receiver");
                        report_descriptor(&descriptor);
                        reports.push(descriptor);
                    }
                }
            }
            kind => println!("    descriptor {kind:#04x}, not standard: {}", hex(&d)),
        }
    }
    println!();
    reports
}

/// A field of a report, as the summary lists it.
struct Field {
    kind: &'static str,
    report: u8,
    from_bit: u32,
    bits: u32,
    what: String,
}

/// Decodes a HID report descriptor: each field of each report with what it carries, and at
/// which bits of its report.
fn report_descriptor(d: &[u8]) {
    for line in d.chunks(16) {
        println!("      {}", hex(line));
    }
    println!();

    #[derive(Clone, Copy, Default)]
    struct Globals {
        page: u32,
        size: u32,
        count: u32,
        report: u8,
        minimum: i32,
        maximum: i32,
    }
    let mut globals = Globals::default();
    let mut pushed: Vec<Globals> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let (mut usage_from, mut usage_to): (Option<u32>, Option<u32>) = (None, None);
    let mut depth = 0usize;
    let mut fields: Vec<Field> = Vec::new();
    let mut at: BTreeMap<(&'static str, u8), u32> = BTreeMap::new();

    let mut i = 0;
    while i < d.len() {
        let prefix = d[i];
        let indent = "  ".repeat(depth + 3);
        if prefix == 0xfe {
            assert!(i + 2 < d.len(), "descriptors: the report descriptor ends inside a long item");
            let n = usize::from(d[i + 1]);
            assert!(i + 3 + n <= d.len(), "descriptors: the report descriptor ends inside a long item");
            println!("{indent}long item {:#04x}: {}", d[i + 2], hex(&d[i + 3..i + 3 + n]));
            i += 3 + n;
            continue;
        }
        let n = [0, 1, 2, 4][usize::from(prefix & 0x03)];
        assert!(i + 1 + n <= d.len(), "descriptors: the report descriptor ends inside an item at byte {i}");
        let data = &d[i + 1..i + 1 + n];
        let unsigned = data.iter().rev().fold(0u32, |value, &byte| value << 8 | u32::from(byte));
        let signed = match n {
            0 => 0,
            1 => i32::from(data[0] as i8),
            2 => i32::from(i16::from_le_bytes([data[0], data[1]])),
            _ => unsigned as i32,
        };
        let full = |usage: u32| if n == 4 { usage } else { globals.page << 16 | usage };
        match (prefix >> 2 & 0x03, prefix >> 4) {
            (0, tag @ (0x08 | 0x09 | 0x0b)) => {
                let kind = match tag {
                    0x08 => "input",
                    0x09 => "output",
                    _ => "feature",
                };
                let constant = unsigned & 0x01 != 0;
                let what = if constant {
                    "padding".to_string()
                } else {
                    let mut names: Vec<String> = usages.iter().map(|&u| usage_name(u)).collect();
                    if let (Some(from), Some(to)) = (usage_from, usage_to) {
                        names.push(format!("{} to {}", usage_name(from), usage_name(to)));
                    }
                    let shape = if unsigned & 0x02 != 0 { "each its own" } else { "an array of" };
                    format!("{shape} {}, {} to {}", names.join(", "), globals.minimum, globals.maximum)
                };
                let bits = globals.size * globals.count;
                let from_bit = at.entry((kind, globals.report)).or_default();
                println!(
                    "{indent}{kind} report {}, bits {} to {}: {} × {} bits, {what}",
                    globals.report,
                    *from_bit,
                    *from_bit + bits - 1,
                    globals.count,
                    globals.size
                );
                fields.push(Field { kind, report: globals.report, from_bit: *from_bit, bits, what });
                *from_bit += bits;
                usages.clear();
                (usage_from, usage_to) = (None, None);
            }
            (0, 0x0a) => {
                let kind = ["physical", "application", "logical", "report", "named array", "usage switch", "usage modifier"]
                    .get(usize::try_from(unsigned).expect("descriptors: a collection kind beyond usize"))
                    .copied()
                    .unwrap_or("vendor");
                let names: Vec<String> = usages.iter().map(|&u| usage_name(u)).collect();
                println!("{indent}{kind} collection: {}", names.join(", "));
                depth += 1;
                usages.clear();
                (usage_from, usage_to) = (None, None);
            }
            (0, 0x0c) => {
                depth = depth.checked_sub(1).expect("descriptors: a collection ends that never began");
            }
            (1, 0x00) => globals.page = unsigned,
            (1, 0x01) => globals.minimum = signed,
            (1, 0x02) => globals.maximum = signed,
            (1, 0x03..=0x06) => {}
            (1, 0x07) => globals.size = unsigned,
            (1, 0x08) => globals.report = u8::try_from(unsigned).expect("descriptors: a report id beyond a byte"),
            (1, 0x09) => globals.count = unsigned,
            (1, 0x0a) => pushed.push(globals),
            (1, 0x0b) => globals = pushed.pop().expect("descriptors: a pop without a push"),
            (2, 0x00) => usages.push(full(unsigned)),
            (2, 0x01) => usage_from = Some(full(unsigned)),
            (2, 0x02) => usage_to = Some(full(unsigned)),
            (kind, tag) => println!("{indent}item of type {kind}, tag {tag:#04x}: {}", hex(data)),
        }
        i += 1 + n;
    }
    assert!(depth == 0, "descriptors: the report descriptor leaves {depth} collection(s) open");

    println!("\n      Reports");
    for ((kind, report), bits) in &at {
        println!("        {kind} report {report}: {bits} bits, {} bytes", bits.div_ceil(8));
    }
    let outputs: Vec<&Field> = fields.iter().filter(|f| f.kind == "output").collect();
    if outputs.is_empty() {
        println!("        nothing the host can send but features");
    }
    for f in fields.iter().filter(|f| f.kind != "input" && f.what != "padding") {
        println!("        {} report {}, bits {} to {}: {}", f.kind, f.report, f.from_bit, f.from_bit + f.bits - 1, f.what);
    }
    println!();
}

fn usage_name(usage: u32) -> String {
    let (page, id) = (usage >> 16, usage & 0xffff);
    let named = match (page, id) {
        (0x01, 0x01) => "Pointer",
        (0x01, 0x02) => "Mouse",
        (0x01, 0x04) => "Joystick",
        (0x01, 0x05) => "Game Pad",
        (0x01, 0x30) => "X",
        (0x01, 0x31) => "Y",
        (0x01, 0x32) => "Z",
        (0x01, 0x33) => "Rx",
        (0x01, 0x34) => "Ry",
        (0x01, 0x35) => "Rz",
        (0x01, 0x39) => "Hat switch",
        (0x01, 0x3d) => "Start",
        (0x01, 0x3e) => "Select",
        (0x01, 0x85) => "System Main Menu",
        (0x0c, 0x01) => "Consumer Control",
        (0x0c, 0x40) => "Menu",
        (0x0c, 0x223) => "AC Home (Android's Home)",
        (0x0c, 0x224) => "AC Back (Android's Back)",
        (0x0f, _) => return format!("force feedback {id:#06x}"),
        (0x09, n) => return format!("Button {n}"),
        (0x08, n) => return format!("LED {n}"),
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    let page = match page {
        0x01 => "Generic Desktop".to_string(),
        0x02 => "Simulation".to_string(),
        0x05 => "Game".to_string(),
        0x06 => "Generic Device".to_string(),
        0x07 => "Keyboard".to_string(),
        0x0c => "Consumer".to_string(),
        0xff00..=0xffff => format!("vendor page {page:#06x}"),
        _ => format!("page {page:#06x}"),
    };
    format!("{page} {id:#06x}")
}

/// Opens every HID interface of the receiver, under either identity.
fn open_all(api: &HidApi) -> Vec<(String, HidDevice)> {
    let devices: Vec<(String, HidDevice)> = api
        .device_list()
        .filter_map(|info| {
            let name = identity(info.vendor_id(), info.product_id())?;
            let device = api.open_path(info.path()).expect("descriptors: opening the receiver as HID");
            Some((format!("{name} interface {}", info.interface_number()), device))
        })
        .collect();
    assert!(!devices.is_empty(), "descriptors: hidapi does not see the receiver, under either identity");
    devices
}

/// Prints each report that differs from the one before on its interface, and which bits
/// changed: press one control at a time to see where it is.
fn listen() {
    let api = HidApi::new().expect("descriptors: starting hidapi");
    let devices = open_all(&api);
    println!("Listening for {} s: press one control at a time.", LISTEN_FOR.as_secs());
    let start = Instant::now();
    let mut last: Vec<Vec<u8>> = vec![Vec::new(); devices.len()];
    let mut buffer = [0u8; 256];
    while start.elapsed() < LISTEN_FOR {
        for (i, (name, device)) in devices.iter().enumerate() {
            let len = device
                .read_timeout(&mut buffer, READ_WAIT_MS)
                .unwrap_or_else(|e| panic!("descriptors: reading {name}: {e}"));
            if len == 0 {
                continue;
            }
            let report = &buffer[..len];
            if report == last[i].as_slice() {
                continue;
            }
            let changes: Vec<String> = if last[i].len() == len {
                report
                    .iter()
                    .zip(&last[i])
                    .enumerate()
                    .filter(|(_, (now, was))| now != was)
                    .map(|(byte, (now, was))| format!("byte {byte} {was:02x}→{now:02x} (bits {:08b})", now ^ was))
                    .collect()
            } else {
                vec![format!("a {len}-byte report, after {} bytes", last[i].len())]
            };
            println!("{:7.3} {name}: {}\n        {}", start.elapsed().as_secs_f32(), hex(report), changes.join(", "));
            last[i] = report.to_vec();
        }
    }
}

/// Asks each interface for every feature report id and prints those it answers.
fn features() {
    let api = HidApi::new().expect("descriptors: starting hidapi");
    for (name, device) in open_all(&api) {
        println!("{name}");
        let mut unanswered = 0;
        let mut refusal = String::new();
        for id in 0..=u8::MAX {
            let mut buffer = [0u8; 256];
            buffer[0] = id;
            match device.get_feature_report(&mut buffer) {
                Ok(len) => println!("  feature report {id:#04x}: {len} bytes: {}", hex(&buffer[..len])),
                Err(e) => {
                    unanswered += 1;
                    refusal = e.to_string();
                }
            }
        }
        println!("  {unanswered} report ids unanswered, the last with: {refusal}\n");
    }
}

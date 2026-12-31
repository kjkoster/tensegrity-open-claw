//! The Focusrite Scarlett 18i20, first generation: its routing, which the program owns.
//!
//! The Focusrite is used as converters only. Its routers choose a source for each of its
//! outputs and for each channel it records to the Mac, and the program sets them all:
//!
//! - the front-panel inputs, analog 1 and 2, to the Mac's first recording channels, and to
//!   the first headphones, lines 7 and 8;
//! - the Mac's first pair to the monitor outputs, 1 and 2, and to the second headphones,
//!   lines 9 and 10;
//! - every other output from the Mac's channel of the same number, and every other recording
//!   channel from the input of the same place;
//! - and in place of ADAT inputs 7 and 8, which nothing feeds, the Mac's first pair back to it
//!   as recording channels 17 and 18: the loopback the ear listens to.
//!
//! No output takes a mix, so the device's mixer, whose gains cannot be read, plays no part.
//!
//! The routing is set over USB with audio class 2 requests to the routers, which macOS lets
//! through while its own audio service holds the device. A setting holds until the device
//! loses power. Stored in the device it survives that, but each store wears its flash, so the
//! program never stores: it only sets, whenever the Focusrite appears and whenever it is found
//! changed. Storing is done by hand, once, with `cargo run --example focusrite -- store`.
//! Requests, units and source numbers as found by trying them on the device.

use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient};
use nusb::{Device, MaybeFuture};
use std::thread;
use std::time::Duration;

const VID: u16 = 0x1235;
const PID: u16 = 0x800c;
const TIMEOUT: Duration = Duration::from_millis(500);
/// How often the bus is looked at, and the routing read while the Focusrite is there.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// Audio class 2 requests: a current value, and the device's memory.
const CUR: u8 = 0x01;
const MEM: u8 = 0x03;
/// The routers, as unit, and the control each channel is set through.
const OUTPUT_ROUTER: u8 = 51;
const RECORDING_ROUTER: u8 = 52;
const ROUTE_CONTROL: u8 = 0x00;
/// Storing the settings in the device's flash: a memory request to the mixer unit, with a
/// fixed value and one fixed byte.
const MIXER_UNIT: u8 = 60;
const STORE_VALUE: u16 = 0x005a;
const STORE_DATA: [u8; 1] = [0xa5];
/// The router of the mixer's inputs, which nothing here uses but which is shown, as unit and
/// control.
const MIXER_INPUT_ROUTER: u8 = 50;
const MIXER_INPUT_CONTROL: u8 = 0x06;
const MIXER_INPUTS: u8 = 18;

/// The sources a router channel can take, by number.
const fn playback(n: i16) -> i16 {
    n - 1
}
const fn analog(n: i16) -> i16 {
    20 + n - 1
}
const fn spdif(n: i16) -> i16 {
    28 + n - 1
}
const fn adat(n: i16) -> i16 {
    30 + n - 1
}

/// Each output's source, from output 1.
pub const OUTPUTS: [i16; 20] = [
    playback(1), // monitor 1
    playback(2), // monitor 2
    playback(3),
    playback(4),
    playback(5),
    playback(6),
    analog(1),    // line 7, headphones 1 left
    analog(2),    // line 8, headphones 1 right
    playback(1),  // line 9, headphones 2 left
    playback(2),  // line 10, headphones 2 right
    playback(11), // S/PDIF
    playback(12),
    playback(13), // ADAT
    playback(14),
    playback(15),
    playback(16),
    playback(17),
    playback(18),
    playback(19),
    playback(20),
];

/// Each recording channel's source, from channel 1.
pub const RECORDING: [i16; 18] = [
    analog(1),
    analog(2),
    analog(3),
    analog(4),
    analog(5),
    analog(6),
    analog(7),
    analog(8),
    spdif(1),
    spdif(2),
    adat(1),
    adat(2),
    adat(3),
    adat(4),
    adat(5),
    adat(6),
    playback(1), // the loopback, in place of ADAT 7
    playback(2), // and ADAT 8
];

/// Starts the Focusrite's thread, which sets the routing whenever the Focusrite appears and
/// whenever it is found changed. Losing the Focusrite costs the ear its loopback and the
/// speakers their sound, but the program waits for it; a Focusrite that is there but will not
/// have its routing read or set is said, and tried again.
pub fn spawn() {
    thread::Builder::new()
        .name("focusrite".into())
        .spawn(run)
        .expect("cannot start the focusrite thread");
}

fn run() -> ! {
    let mut present = false;
    let mut last_complaint = None;
    loop {
        match open() {
            Ok(Some(device)) => {
                // Whether the tables are due: the Focusrite just appeared. They are due too when
                // its routing is set again, which `route` sees to.
                let mut show = false;
                if !present {
                    eprintln!("focusrite: found");
                    present = true;
                    show = true;
                }
                // A routing the device will not give or take is said, and tried again at the
                // next look: a Focusrite just plugged in may not answer yet, or be gone again.
                match route(&device, show) {
                    Ok(()) => last_complaint = None,
                    Err(e) => {
                        complain(&mut last_complaint, e);
                        // Found again once it answers, and its tables shown then.
                        present = false;
                    }
                }
            }
            Ok(None) => {
                if present {
                    eprintln!("focusrite: gone; waiting for it on the USB bus");
                    present = false;
                }
            }
            Err(e) => complain(&mut last_complaint, e),
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// Sets the routing if it differs, and shows the tables if it was set or `show` asks.
fn route(device: &Device, mut show: bool) -> Result<(), String> {
    if let Some(differs) = routing_differs(device)? {
        eprintln!("focusrite: {differs}; setting the routing");
        set(device)?;
        eprintln!("focusrite: routing set");
        show = true;
    }
    if show {
        for line in tables(device)?.lines() {
            eprintln!("focusrite: {line}");
        }
    }
    Ok(())
}

/// Says a complaint once, not every time it stands.
fn complain(last: &mut Option<String>, complaint: String) {
    if last.as_ref() != Some(&complaint) {
        eprintln!("focusrite: {complaint}");
        *last = Some(complaint);
    }
}

/// The Focusrite, opened without claiming anything, if it is on the bus.
pub fn open() -> Result<Option<Device>, String> {
    let devices = nusb::list_devices().wait().map_err(|e| format!("cannot list USB devices: {e}"))?;
    let Some(info) = devices.into_iter().find(|d| d.vendor_id() == VID && d.product_id() == PID) else {
        return Ok(None);
    };
    info.open()
        .wait()
        .map(Some)
        .map_err(|e| format!("cannot open the Scarlett 18i20: {e}"))
}

/// Every route the device has, as (router, index, source), in the order the tables give.
pub fn read(device: &Device) -> Result<Vec<(u8, u8, i16)>, String> {
    let mut routes = Vec::new();
    for (router, count) in [(OUTPUT_ROUTER, OUTPUTS.len()), (RECORDING_ROUTER, RECORDING.len())] {
        for index in 0..count as u8 {
            routes.push((router, index, read_route(device, router, index)?));
        }
    }
    Ok(routes)
}

/// Every route as the program wants it, in the same order.
pub fn wanted() -> Vec<(u8, u8, i16)> {
    let outputs = OUTPUTS.iter().enumerate().map(|(i, &source)| (OUTPUT_ROUTER, i as u8, source));
    let recording = RECORDING.iter().enumerate().map(|(i, &source)| (RECORDING_ROUTER, i as u8, source));
    outputs.chain(recording).collect()
}

/// How the device's routing differs from the wanted one, if it does.
pub fn routing_differs(device: &Device) -> Result<Option<String>, String> {
    let differing: Vec<String> = read(device)?
        .into_iter()
        .zip(wanted())
        .filter(|(have, want)| have != want)
        .map(|((router, index, have), (_, _, want))| {
            format!("{} has {}, not {}", name(router, index), source_name(have), source_name(want))
        })
        .collect();
    Ok(match differing.len() {
        0 => None,
        1 => Some(differing[0].clone()),
        n => Some(format!("{}, and {} more routes differ", differing[0], n - 1)),
    })
}

/// Sets every route, and reads them back.
pub fn set(device: &Device) -> Result<(), String> {
    for (router, index, source) in wanted() {
        write_route(device, router, index, source)?;
    }
    match routing_differs(device)? {
        None => Ok(()),
        Some(differs) => Err(format!("set the routing, but it reads back otherwise: {differs}")),
    }
}

/// Sets every route, reads them back, and stores the routing in the device.
#[allow(dead_code, reason = "cerebellum never stores; the focusrite example does, by hand")]
pub fn store(device: &Device) -> Result<(), String> {
    set(device)?;
    device
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: MEM,
                value: STORE_VALUE,
                index: u16::from(MIXER_UNIT) << 8,
                data: &STORE_DATA,
            },
            TIMEOUT,
        )
        .wait()
        .map_err(|e| format!("cannot store the routing in the device: {e}"))
}

/// The routing as tables, source on the left and what it feeds on the right, each route
/// against the table it should match; and what feeds the mixer's inputs.
pub fn tables(device: &Device) -> Result<String, String> {
    let mut text = String::new();
    let rows: Vec<_> = read(device)?.into_iter().zip(wanted()).collect();
    let (outputs, recording) = rows.split_at(OUTPUTS.len());
    let mut differing = 0;
    for (title, rows) in [("Outputs", outputs), ("Recording to the Mac", recording)] {
        text += &format!("{title}\n\n");
        text += &format!("  {:<32} {:<26} {}\n", "Source", "Feeds", "Table");
        text += &format!("  {:<32} {:<26} {}\n", "-".repeat(32), "-".repeat(26), "-----");
        for &((router, index, have), (_, _, want)) in rows {
            let table_says = if have == want {
                "as the table".to_string()
            } else {
                differing += 1;
                format!("differs: the table has {}", source_name(want))
            };
            text += &format!("  {:<32} {:<26} {table_says}\n", source_name(have), name(router, index));
        }
        text += "\n";
    }
    text += &match differing {
        0 => "The routing is as the table has it.\n\n".to_string(),
        n => format!("{n} route(s) differ from the table.\n\n"),
    };

    // The mixer's gains are not shown: on this unit they read 0 dB whatever they are.
    text += "Mixer inputs, which the routing does not use\n\n";
    text += &format!("  {:<32} {}\n", "Source", "Feeds");
    text += &format!("  {:<32} {}\n", "-".repeat(32), "-".repeat(14));
    for input in 0..MIXER_INPUTS {
        let source = read_control(device, MIXER_INPUT_ROUTER, MIXER_INPUT_CONTROL, input)?;
        text += &format!("  {:<32} Mixer in {}\n", source_name(source), input + 1);
    }
    Ok(text)
}

/// A route by what it feeds: the outputs as they are marked on the device, the headphones
/// carrying lines 7 to 10, and the recording channels as the Mac numbers them.
pub fn name(router: u8, index: u8) -> String {
    let n = index + 1;
    match (router, n) {
        (OUTPUT_ROUTER, 1) => "Monitor L (output 1)".into(),
        (OUTPUT_ROUTER, 2) => "Monitor R (output 2)".into(),
        (OUTPUT_ROUTER, 7) => "Line 7, headphones 1 L".into(),
        (OUTPUT_ROUTER, 8) => "Line 8, headphones 1 R".into(),
        (OUTPUT_ROUTER, 9) => "Line 9, headphones 2 L".into(),
        (OUTPUT_ROUTER, 10) => "Line 10, headphones 2 R".into(),
        (OUTPUT_ROUTER, 3..=10) => format!("Line {n}"),
        (OUTPUT_ROUTER, 11) => "S/PDIF out L".into(),
        (OUTPUT_ROUTER, 12) => "S/PDIF out R".into(),
        (OUTPUT_ROUTER, _) => format!("ADAT out {}", n - 12),
        (RECORDING_ROUTER, _) => format!("Mac recording {n}"),
        _ => format!("unit {router} channel {n}"),
    }
}

/// A source by name, from its number: the Mac's playback channels, the physical inputs by
/// kind, the mixes, and off.
pub fn source_name(source: i16) -> String {
    match source {
        -1 => "Off".into(),
        0..=19 => format!("Playback {} (from the Mac)", source + 1),
        20..=27 => format!("Analog in {}", source - 19),
        28 => "S/PDIF in L".into(),
        29 => "S/PDIF in R".into(),
        30..=37 => format!("ADAT in {}", source - 29),
        38..=45 => format!("Mix {}", char::from(b'A' + (source - 38) as u8)),
        _ => format!("Unknown {source}, taken as off"),
    }
}

/// One control's current value, of a unit, at an index. Some controls answer with one byte,
/// a signed one, though two are asked for.
pub fn read_control(device: &Device, unit: u8, control: u8, index: u8) -> Result<i16, String> {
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
        .map_err(|e| format!("cannot read unit {unit}, control {control}, index {index}: {e}"))?;
    match data.as_slice() {
        &[low, high] => Ok(i16::from_le_bytes([low, high])),
        &[byte] => Ok(i16::from(byte as i8)),
        _ => Err(format!("unit {unit}, control {control}, index {index} came as {} byte(s): {data:02x?}", data.len())),
    }
}

fn read_route(device: &Device, router: u8, index: u8) -> Result<i16, String> {
    read_control(device, router, ROUTE_CONTROL, index).map_err(|e| format!("{}: {e}", name(router, index)))
}

fn write_route(device: &Device, router: u8, index: u8, source: i16) -> Result<(), String> {
    device
        .control_out(
            ControlOut {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: CUR,
                value: u16::from(ROUTE_CONTROL) << 8 | u16::from(index),
                index: u16::from(router) << 8,
                data: &source.to_le_bytes(),
            },
            TIMEOUT,
        )
        .wait()
        .map_err(|e| format!("cannot set {}: {e}", name(router, index)))
}

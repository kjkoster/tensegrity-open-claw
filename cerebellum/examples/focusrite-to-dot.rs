//! Reads the internal routing of the Focusrite Scarlett 18i20, first generation, over USB, and
//! draws it: `focusrite.dot` in the repository root, rendered to `focusrite.svg` by Graphviz.
//! It only reads; it sets nothing.
//!
//! The routing lives in the device's audio control interface, which macOS's `usbaudiod` holds;
//! the probe found that its controls can still be read without claiming it. Which unit holds
//! what, how it is addressed and how a source is numbered follow Linux's driver for the first
//! generation (`sound/usb/mixer_scarlett.c`), as remembered, not as read: each connection is
//! labelled with the raw value it was read as, so a wrong guess shows.
//!
//! Run on the Mac, with the Focusrite plugged in and Graphviz installed:
//!
//! ```text
//! cargo run --release -p cerebellum --example focusrite-to-dot
//! ```

use nusb::transfer::{ControlIn, ControlType, Recipient};
use nusb::{Device, MaybeFuture};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const FOCUSRITE: u16 = 0x1235;
const SCARLETT_18I20_GEN1: u16 = 0x800c;
const TIMEOUT: Duration = Duration::from_millis(500);
/// The audio control interface, and the audio class 2 request for a current value.
const CONTROL_INTERFACE: u16 = 0;
const CUR: u8 = 0x01;

/// The units, as the descriptors list them, and the control each is read through.
const OUTPUT_ROUTER: (u8, u8) = (51, 0x00);
const RECORDING_ROUTER: (u8, u8) = (52, 0x00);
const MIXER_INPUT_ROUTER: (u8, u8) = (50, 0x06);
const MIXER: (u8, u8) = (60, 0x00);

const OUTPUTS: usize = 20;
const RECORDING_CHANNELS: usize = 18;
const MIXER_INPUTS: usize = 18;
const MIXES: usize = 8;
/// A mixer gain is in 1/256 dB; this is its floor, which is off.
const GAIN_OFF: i16 = i16::MIN;

fn main() {
    let device = open();

    let mut outputs = Vec::new();
    for channel in 0..OUTPUTS {
        outputs.push(read(&device, OUTPUT_ROUTER, channel, "output source"));
    }
    let mut recording = Vec::new();
    for channel in 0..RECORDING_CHANNELS {
        recording.push(read(&device, RECORDING_ROUTER, channel, "recording source"));
    }
    let mut mixer_inputs = Vec::new();
    for input in 0..MIXER_INPUTS {
        mixer_inputs.push(read(&device, MIXER_INPUT_ROUTER, input, "mixer input source"));
    }
    let mut gains = vec![[0i16; MIXES]; MIXER_INPUTS];
    for (input, row) in gains.iter_mut().enumerate() {
        for (mix, gain) in row.iter_mut().enumerate() {
            *gain = read(&device, MIXER, input << 3 | mix, "mixer gain");
        }
    }

    let dot = render(&outputs, &recording, &mixer_inputs, &gains);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let dot_path = root.join("focusrite.dot");
    let svg_path = root.join("focusrite.svg");
    if let Err(e) = std::fs::write(&dot_path, dot) {
        panic!("cannot write {}: {e}", dot_path.display());
    }
    println!("wrote {}", dot_path.display());
    let status = Command::new("dot")
        .arg("-Tsvg")
        .arg(&dot_path)
        .arg("-o")
        .arg(&svg_path)
        .status()
        .unwrap_or_else(|e| panic!("cannot run Graphviz's dot, which renders the SVG: {e}"));
    assert!(status.success(), "Graphviz's dot failed rendering {}: {status}", dot_path.display());
    println!("wrote {}", svg_path.display());
}

/// The Focusrite, opened without claiming anything.
fn open() -> Device {
    let devices = nusb::list_devices().wait().unwrap_or_else(|e| panic!("cannot list USB devices: {e}"));
    let info = devices
        .into_iter()
        .find(|d| d.vendor_id() == FOCUSRITE && d.product_id() == SCARLETT_18I20_GEN1)
        .unwrap_or_else(|| panic!("no Scarlett 18i20 ({FOCUSRITE:04x}:{SCARLETT_18I20_GEN1:04x}) on the bus"));
    info.open().wait().unwrap_or_else(|e| panic!("cannot open the Scarlett 18i20: {e}"))
}

/// One control's current value: a unit's control, at an index. Asked for as two bytes; some
/// controls, the mixer inputs' sources among them, answer with one, a signed byte.
fn read(device: &Device, (unit, control): (u8, u8), index: usize, what: &str) -> i16 {
    let index_byte = u8::try_from(index).unwrap_or_else(|_| panic!("{what} {index} does not fit a request"));
    let data = device
        .control_in(
            ControlIn {
                control_type: ControlType::Class,
                recipient: Recipient::Interface,
                request: CUR,
                value: u16::from(control) << 8 | u16::from(index_byte),
                index: u16::from(unit) << 8 | CONTROL_INTERFACE,
                length: 2,
            },
            TIMEOUT,
        )
        .wait()
        .unwrap_or_else(|e| panic!("cannot read {what} {index} from unit {unit}, control {control:#04x}: {e}"));
    match data.as_slice() {
        &[low, high] => i16::from_le_bytes([low, high]),
        &[byte] => i16::from(byte as i8),
        _ => panic!("{what} {index} from unit {unit} came as {} byte(s), not 1 or 2: {data:02x?}", data.len()),
    }
}

/// A source's node and its label, by its number in a router: off, playback from the computer,
/// the physical inputs, and the mixes.
fn source(value: i16) -> Option<(String, String)> {
    let n = i32::from(value);
    let (id, label) = match n {
        -1 => return None,
        0..=19 => (format!("pcm{n}"), format!("Playback {}", n + 1)),
        20..=27 => (format!("analog{}", n - 20), format!("Analog in {}", n - 19)),
        28..=29 => (format!("spdif{}", n - 28), format!("S/PDIF in {}", n - 27)),
        30..=37 => (format!("adat{}", n - 30), format!("ADAT in {}", n - 29)),
        38..=45 => (format!("mix{}", n - 38), format!("Mix {}", char::from(b'A' + (n - 38) as u8))),
        _ => (format!("unknown{n}"), format!("Unknown source {n}")),
    };
    Some((id, label))
}

/// The physical outputs, by their place among the twenty: the monitor pair, the line outputs,
/// the headphones mirroring lines 7 to 10, S/PDIF, and ADAT.
fn output_label(channel: usize) -> String {
    match channel {
        0 => "Monitor 1 (L)".into(),
        1 => "Monitor 2 (R)".into(),
        6 | 7 => format!("Line {} / Headphones 1", channel + 1),
        8 | 9 => format!("Line {} / Headphones 2", channel + 1),
        2..=9 => format!("Line {}", channel + 1),
        10 | 11 => format!("S/PDIF out {}", channel - 9),
        _ => format!("ADAT out {}", channel - 11),
    }
}

fn render(outputs: &[i16], recording: &[i16], mixer_inputs: &[i16], gains: &[[i16; MIXES]]) -> String {
    let mut dot = String::new();
    let mut line = |text: String| writeln!(dot, "{text}").expect("writing to a String cannot fail");
    line("// The Focusrite Scarlett 18i20's internal routing, as read from it by".into());
    line("// cerebellum/examples/focusrite-to-dot.rs. Generated; do not edit.".into());
    line("digraph focusrite {".into());
    line("  rankdir=LR;".into());
    line("  node [shape=box, fontname=\"Helvetica\", fontsize=10];".into());
    line("  edge [fontname=\"Helvetica\", fontsize=8];".into());

    // Every source any router names, declared in its group.
    let mut used: Vec<(String, String)> = Vec::new();
    for &value in outputs.iter().chain(recording).chain(mixer_inputs) {
        if let Some(node) = source(value)
            && !used.contains(&node)
        {
            used.push(node);
        }
    }
    let group = |prefix: &str| -> Vec<&(String, String)> { used.iter().filter(|(id, _)| id.starts_with(prefix)).collect() };
    let mut cluster = |name: &str, label: &str, nodes: Vec<(String, String)>| {
        line(format!("  subgraph cluster_{name} {{"));
        line(format!("    label=\"{label}\";"));
        for (id, node_label) in nodes {
            line(format!("    {id} [label=\"{node_label}\"];"));
        }
        line("  }".into());
    };
    cluster("playback", "From the Mac (playback)", group("pcm").into_iter().cloned().collect());
    let mut physical: Vec<(String, String)> = Vec::new();
    for prefix in ["analog", "spdif", "adat", "unknown"] {
        physical.extend(group(prefix).into_iter().cloned());
    }
    cluster("inputs", "Physical inputs", physical);
    let mixer_nodes: Vec<(String, String)> = (0..MIXER_INPUTS)
        .map(|i| (format!("min{i}"), format!("Mixer in {}", i + 1)))
        .chain((0..MIXES).map(|m| (format!("mix{m}"), format!("Mix {}", char::from(b'A' + m as u8)))))
        .collect();
    cluster("mixer", "Mixer", mixer_nodes);
    cluster(
        "outputs",
        "Physical outputs",
        (0..outputs.len()).map(|c| (format!("out{c}"), output_label(c))).collect(),
    );
    cluster(
        "recording",
        "To the Mac (recording)",
        (0..recording.len()).map(|c| (format!("rec{c}"), format!("Recording {}", c + 1))).collect(),
    );

    let mut route = |from: i16, to: String| {
        if let Some((id, _)) = source(from) {
            line(format!("  {id} -> {to} [label=\"{from}\"];"));
        }
    };
    for (i, &value) in mixer_inputs.iter().enumerate() {
        route(value, format!("min{i}"));
    }
    for (c, &value) in outputs.iter().enumerate() {
        route(value, format!("out{c}"));
    }
    for (c, &value) in recording.iter().enumerate() {
        route(value, format!("rec{c}"));
    }
    for (i, row) in gains.iter().enumerate() {
        for (m, &gain) in row.iter().enumerate() {
            if gain != GAIN_OFF {
                line(format!("  min{i} -> mix{m} [label=\"{:+.1} dB\", style=dashed];", f64::from(gain) / 256.0));
            }
        }
    }
    line("}".into());
    dot
}

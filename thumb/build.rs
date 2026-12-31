//! Generates the controls' names from the pads' QLC+ input profiles in `fixtures/`, one per
//! identity of each pad, so no name is written in the code. A profile the generated code
//! could not stand behind fails the build: a channel with no number or no name, a type other
//! than Button or Slider, or two channels with one number. Whether each channel is the control
//! the report has there is checked when the crate compiles, in `lib.rs`.

use roxmltree::{Document, ParsingOptions};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

/// Each profile, and the name of the constant generated from it.
const PROFILES: [(&str, &str); 4] = [
    ("WIRED_PS3", "fixtures/Generic-Wired PS3 gamepad.qxi"),
    ("SUZA", "fixtures/Suza International-50G-RFXPG.qxi"),
    ("PC_PS3_ANDROID", "fixtures/ShanWan-PC PS3 Android.qxi"),
    ("XBOX_360", "fixtures/ShanWan-XBOX 360 For Windows.qxi"),
];

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let mut out = String::new();
    for (constant, profile) in PROFILES {
        let path = root.join(profile);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{profile}: {e}"));
        render(&mut out, constant, profile, &read(&text, profile));
    }
    let generated = PathBuf::from(env::var("OUT_DIR").unwrap()).join("profile.rs");
    fs::write(&generated, out).unwrap_or_else(|e| panic!("{}: {e}", generated.display()));
}

/// Each channel's name and whether it is a button, by number.
fn read(text: &str, profile: &str) -> BTreeMap<usize, (String, bool)> {
    // QLC+ files open with a `<!DOCTYPE>`, which roxmltree refuses unless told otherwise.
    let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    let doc = Document::parse_with_options(text, options).unwrap_or_else(|e| panic!("{profile}: {e}"));

    let mut channels = BTreeMap::new();
    for channel in doc.descendants().filter(|n| n.has_tag_name("Channel")) {
        let number: usize = channel
            .attribute("Number")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("{profile}: a channel has no usable Number"));
        let name = channel
            .children()
            .find(|n| n.has_tag_name("Name"))
            .and_then(|n| n.text())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| panic!("{profile}: channel {number} has no name"));
        let button = match channel.children().find(|n| n.has_tag_name("Type")).and_then(|n| n.text()) {
            Some("Button") => true,
            Some("Slider") => false,
            other => panic!("{profile}: channel {number} is of type {other:?}, not Button or Slider"),
        };
        if let Some((earlier, _)) = channels.insert(number, (name.to_string(), button)) {
            panic!("{profile}: channel {number} is both {earlier:?} and {name:?}");
        }
    }
    channels
}

fn render(out: &mut String, constant: &str, profile: &str, channels: &BTreeMap<usize, (String, bool)>) {
    writeln!(out, "/// `{profile}`: each channel's number, name, and whether it is a button.").unwrap();
    writeln!(out, "pub const {constant}: &[(usize, &str, bool)] = &[").unwrap();
    for (number, (name, button)) in channels {
        writeln!(out, "    ({number}, {name:?}, {button}),").unwrap();
    }
    writeln!(out, "];").unwrap();
}

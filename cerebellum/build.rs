//! Generates the patch from `clockwork.qxw` and the fixture definitions in `fixtures/`, so no
//! address, channel offset or value band is written in the show's code.
//!
//! For each fixture model the workspace patches, a module named after it holds a `Fixture`
//! struct with a `Channel` per channel of its mode, a module per channel whose definition names
//! its bands, with a `Capability` per band and `ALL` in the definition's order, and `PATCHED`,
//! every fixture of that model, in address order. A moving head's module also has its pan and
//! tilt travel, `PAN_TRAVEL` and `TILT_TRAVEL`. `PATCH` lists them all, for the log.
//!
//! Anything the generated code could not stand behind fails the build: a fixture with no
//! definition here, one model in two modes, a fixture outside the first universe or overlapping
//! another, two channels or bands that come out as one name.

use roxmltree::{Document, Node, ParsingOptions};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Slots in the one universe.
const SLOTS: usize = 512;

struct Capability {
    name: String,
    min: u8,
    max: u8,
    colour: Option<[u8; 3]>,
}

struct Definition {
    file: String,
    /// Each channel's bands, by channel name; empty where the definition names none.
    channels: BTreeMap<String, Vec<Capability>>,
    /// Each mode's channels, in slot order.
    modes: BTreeMap<String, Vec<String>>,
    /// How far a moving head's pan and tilt travel, in degrees; `None` for any other fixture.
    travel: Option<(f64, f64)>,
}

struct Patched {
    name: String,
    manufacturer: String,
    model: String,
    mode: String,
    /// The first slot, 0-based, as the workspace stores it.
    address: usize,
}

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("..");
    let workspace = root.join("clockwork.qxw");
    let fixtures = root.join("fixtures");
    println!("cargo:rerun-if-changed={}", workspace.display());
    println!("cargo:rerun-if-changed={}", fixtures.display());

    let patched = read_workspace(&workspace);
    let definitions = read_definitions(&fixtures);
    check_slots(&patched, &definitions);

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("patch.rs");
    fs::write(out, render(&patched, &definitions)).unwrap();
}

/// The fixtures the workspace patches, in address order.
fn read_workspace(path: &Path) -> Vec<Patched> {
    let text = read(path);
    let doc = parse(&text, path);
    let mut patched: Vec<Patched> = doc
        .descendants()
        .filter(|n| n.has_tag_name("Fixture") && n.parent().is_some_and(|p| p.has_tag_name("Engine")))
        .map(|fixture| {
            let field = |tag| child_text(fixture, tag).unwrap_or_else(|| panic!("{}: a fixture has no {tag}", path.display()));
            let name = field("Name").to_string();
            let number = |tag| -> usize {
                field(tag).parse().unwrap_or_else(|e| panic!("{}: {name}'s {tag}: {e}", path.display()))
            };
            let universe = number("Universe");
            if universe != 0 {
                panic!("{}: {name} is in universe {}; the show has one", path.display(), universe + 1);
            }
            Patched {
                manufacturer: field("Manufacturer").to_string(),
                model: field("Model").to_string(),
                mode: field("Mode").to_string(),
                address: number("Address"),
                name,
            }
        })
        .collect();
    patched.sort_by_key(|p| p.address);
    patched
}

/// Every definition in `fixtures/`, by manufacturer and model.
fn read_definitions(dir: &Path) -> BTreeMap<(String, String), Definition> {
    let mut definitions = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "qxf") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let text = read(&path);
        let doc = parse(&text, &path);
        let top = doc.root_element();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let required = |node: Node, tag: &str| -> String {
            child_text(node, tag)
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| panic!("{file}: a {} has no {tag}", node.tag_name().name()))
        };
        let named = |node: Node| -> String {
            node.attribute("Name")
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| panic!("{file}: a {} has no Name", node.tag_name().name()))
                .to_string()
        };
        let key = (required(top, "Manufacturer"), required(top, "Model"));
        let channels: BTreeMap<String, Vec<Capability>> = top
            .children()
            .filter(|n| n.has_tag_name("Channel"))
            .map(|channel| {
                let name = named(channel);
                let capabilities = channel
                    .children()
                    .filter(|n| n.has_tag_name("Capability"))
                    .map(|cap| {
                        let capability = Capability {
                            name: cap
                                .text()
                                .map(str::trim)
                                .filter(|t| !t.is_empty())
                                .unwrap_or_else(|| panic!("{file}: a band of {name} has no name"))
                                .to_string(),
                            min: attribute(cap, "Min", &file),
                            max: attribute(cap, "Max", &file),
                            colour: cap.attribute("Res1").and_then(|res| colour(res, &file, &name)),
                        };
                        if capability.min > capability.max {
                            panic!("{file}: {name}'s {} runs from {} down to {}", capability.name, capability.min, capability.max);
                        }
                        capability
                    })
                    .collect();
                (name, capabilities)
            })
            .collect();
        let modes = top
            .children()
            .filter(|n| n.has_tag_name("Mode"))
            .map(|mode| {
                let name = named(mode);
                let mut numbered: Vec<(usize, String)> = mode
                    .children()
                    .filter(|n| n.has_tag_name("Channel"))
                    .map(|c| {
                        let channel = c.text().map(str::trim).unwrap_or_default().to_string();
                        if !channels.contains_key(&channel) {
                            panic!("{file}: mode {name:?} has channel {channel:?}, which the file does not define");
                        }
                        (attribute(c, "Number", &file), channel)
                    })
                    .collect();
                numbered.sort_by_key(|(number, _)| *number);
                if numbered.iter().enumerate().any(|(i, (number, _))| *number != i) {
                    panic!("{file}: mode {name:?} does not number its channels 0, 1, 2, … without gaps");
                }
                (name, numbered.into_iter().map(|(_, channel)| channel).collect())
            })
            .collect();
        let travel = top
            .children()
            .filter(|n| n.has_tag_name("Physical"))
            .flat_map(|physical| physical.children())
            .find(|n| n.has_tag_name("Focus") && n.attribute("Type") == Some("Head"))
            .map(|focus| {
                let pan: f64 = attribute(focus, "PanMax", &file);
                let tilt: f64 = attribute(focus, "TiltMax", &file);
                if pan <= 0.0 || tilt <= 0.0 {
                    panic!("{file}: a moving head whose pan travels {pan}° and tilt {tilt}°");
                }
                (pan, tilt)
            });
        if definitions.insert(key.clone(), Definition { file, channels, modes, travel }).is_some() {
            panic!("fixtures/ has two definitions of {} {}", key.0, key.1);
        }
    }
    definitions
}

/// Every patched fixture has its definition and mode here, fits in the universe and overlaps
/// no other.
fn check_slots(patched: &[Patched], definitions: &BTreeMap<(String, String), Definition>) {
    let mut owner: Vec<Option<&str>> = vec![None; SLOTS];
    for fixture in patched {
        let channels = mode(fixture, definitions).len();
        for slot in fixture.address..fixture.address + channels {
            match owner.get_mut(slot) {
                None => panic!("clockwork.qxw: {} runs past slot {SLOTS}", fixture.name),
                Some(Some(other)) => panic!("clockwork.qxw: {} overlaps {other} at slot {}", fixture.name, slot + 1),
                Some(free) => *free = Some(&fixture.name),
            }
        }
    }
}

fn definition<'a>(fixture: &Patched, definitions: &'a BTreeMap<(String, String), Definition>) -> &'a Definition {
    definitions
        .get(&(fixture.manufacturer.clone(), fixture.model.clone()))
        .unwrap_or_else(|| panic!("clockwork.qxw patches {}, a {} {}, and fixtures/ has no definition of it", fixture.name, fixture.manufacturer, fixture.model))
}

fn mode<'a>(fixture: &Patched, definitions: &'a BTreeMap<(String, String), Definition>) -> &'a [String] {
    let def = definition(fixture, definitions);
    def.modes
        .get(&fixture.mode)
        .unwrap_or_else(|| panic!("clockwork.qxw patches {} in mode {:?}, which {} does not have", fixture.name, fixture.mode, def.file))
}

fn render(patched: &[Patched], definitions: &BTreeMap<(String, String), Definition>) -> String {
    let mut out = String::new();
    out.push_str(
        "// Generated by cerebellum's build script from clockwork.qxw and fixtures/. Do not edit.

/// Slots in the one universe; every frame carries all of them.
pub const SLOTS: usize = 512;

/// One channel of one patched fixture: its slot in the frame, 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    pub slot: usize,
}

impl Channel {
    pub fn set(self, frame: &mut [u8; SLOTS], value: u8) {
        frame[self.slot] = value;
    }
}

/// A band of a channel's values, as its definition names it, with the colour it gives where
/// the definition says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    pub name: &'static str,
    pub min: u8,
    pub max: u8,
    pub colour: Option<[u8; 3]>,
}

/// A patched fixture as the workspace names it, and its channels' slots, for the log.
pub struct Patched {
    pub name: &'static str,
    pub model: &'static str,
    pub mode: &'static str,
    pub channels: &'static [(&'static str, usize)],
}

",
    );

    // Every fixture, for the log.
    writeln!(out, "pub const PATCH: &[Patched] = &[").unwrap();
    for fixture in patched {
        let channels: Vec<String> = mode(fixture, definitions)
            .iter()
            .enumerate()
            .map(|(i, channel)| format!("({channel:?}, {})", fixture.address + i))
            .collect();
        writeln!(
            out,
            "    Patched {{ name: {:?}, model: {:?}, mode: {:?}, channels: &[{}] }},",
            fixture.name,
            format!("{} {}", fixture.manufacturer, fixture.model),
            fixture.mode,
            channels.join(", ")
        )
        .unwrap();
    }
    writeln!(out, "];").unwrap();

    // A module per model.
    let mut by_model: BTreeMap<(String, String), Vec<&Patched>> = BTreeMap::new();
    for fixture in patched {
        by_model.entry((fixture.manufacturer.clone(), fixture.model.clone())).or_default().push(fixture);
    }
    for ((manufacturer, model), fixtures) in &by_model {
        let first = fixtures[0];
        if let Some(other) = fixtures.iter().find(|f| f.mode != first.mode) {
            panic!("clockwork.qxw patches {} {} in two modes, {:?} for {} and {:?} for {}", manufacturer, model, first.mode, first.name, other.mode, other.name);
        }
        let def = definition(first, definitions);
        let channels = mode(first, definitions);
        let fields: Vec<String> = channels.iter().map(|c| snake(c)).collect();
        unique(&fields, &format!("{}'s channels", def.file));

        writeln!(out, "\n/// {manufacturer} {model}, {}, from `fixtures/{}`.", first.mode, def.file).unwrap();
        writeln!(out, "pub mod {} {{", snake(&format!("{manufacturer} {model}"))).unwrap();
        writeln!(out, "    use super::Channel;\n").unwrap();
        writeln!(out, "    #[derive(Clone, Copy, Debug)]\n    pub struct Fixture {{").unwrap();
        for field in &fields {
            writeln!(out, "        pub {field}: Channel,").unwrap();
        }
        writeln!(out, "    }}\n").unwrap();

        if let Some((pan, tilt)) = def.travel {
            writeln!(out, "    /// How far pan and tilt travel, in degrees.").unwrap();
            writeln!(out, "    pub const PAN_TRAVEL: f64 = {pan:?};\n    pub const TILT_TRAVEL: f64 = {tilt:?};\n").unwrap();
        }

        for (channel, field) in channels.iter().zip(&fields) {
            let capabilities = &def.channels[channel];
            if capabilities.is_empty() {
                continue;
            }
            let names: Vec<String> = capabilities.iter().map(|c| upper(&c.name)).collect();
            unique(&names, &format!("{}'s {channel} bands", def.file));
            writeln!(out, "    /// {channel}'s bands.\n    pub mod {field} {{").unwrap();
            writeln!(out, "        use super::super::Capability;\n").unwrap();
            for (cap, name) in capabilities.iter().zip(&names) {
                let colour = match cap.colour {
                    Some([r, g, b]) => format!("Some([{r}, {g}, {b}])"),
                    None => "None".to_string(),
                };
                writeln!(
                    out,
                    "        pub const {name}: Capability = Capability {{ name: {:?}, min: {}, max: {}, colour: {colour} }};",
                    cap.name, cap.min, cap.max
                )
                .unwrap();
            }
            writeln!(out, "        pub const ALL: &[Capability] = &[{}];", names.join(", ")).unwrap();
            writeln!(out, "    }}\n").unwrap();
        }

        writeln!(out, "    /// Every patched {model}, in address order.").unwrap();
        writeln!(out, "    pub const PATCHED: [Fixture; {}] = [", fixtures.len()).unwrap();
        for fixture in fixtures {
            let slots: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, field)| format!("{field}: Channel {{ slot: {} }}", fixture.address + i))
                .collect();
            writeln!(out, "        // {}\n        Fixture {{ {} }},", fixture.name, slots.join(", ")).unwrap();
        }
        writeln!(out, "    ];\n}}").unwrap();
    }
    out
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// QLC+ files open with a `<!DOCTYPE>`, which roxmltree refuses unless told otherwise.
fn parse<'a>(text: &'a str, path: &Path) -> Document<'a> {
    let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    Document::parse_with_options(text, options).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn child_text<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children().find(|n| n.has_tag_name(tag)).and_then(|n| n.text())
}

fn attribute<T: std::str::FromStr>(node: Node, name: &str, file: &str) -> T {
    node.attribute(name)
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("{file}: a {} has no usable {name}", node.tag_name().name()))
}

/// A band's `Res1` as a colour, where it is one. QLC+ puts either a colour, `#rrggbb`, or an
/// image's path there; a path is no colour, and a `#` that is not six hex digits is an error.
fn colour(res: &str, file: &str, channel: &str) -> Option<[u8; 3]> {
    let hex = res.strip_prefix('#')?;
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    match (hex.len(), byte(0), byte(2), byte(4)) {
        (6, Some(r), Some(g), Some(b)) => Some([r, g, b]),
        _ => panic!("{file}: a band of {channel} has colour {res:?}, which is not #rrggbb"),
    }
}

/// The words of a name, lower case: `Pink + Light Blue` is `pink`, `light`, `blue`.
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn snake(name: &str) -> String {
    let ident = words(name).join("_");
    if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{ident}")
    } else {
        ident
    }
}

fn upper(name: &str) -> String {
    snake(name).to_uppercase()
}

fn unique(names: &[String], what: &str) {
    for (i, name) in names.iter().enumerate() {
        if names[..i].contains(name) {
            panic!("{what} give the name {name} twice");
        }
    }
}

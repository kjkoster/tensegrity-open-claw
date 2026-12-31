//! Ingests the patch from a QLC+ workspace at build time, resolves the show calendar
//! (see [`calendar`]), and turns a device's OSCQuery file into the brain's decoders (see
//! [`osc`]).
//!
//! One rig, one workspace: the rig crate's build script calls [`ingest`] with its own
//! `.qxw`, and the fixtures it names are generated inside that rig's crate.
//!
//! Ingesting at build time rather than committing a generated file means the workspace
//! and the daemon cannot drift apart: there is no stale copy to go stale. `cargo` is
//! told to watch the workspace, so saving in QLC+ is enough to make the next build pick
//! the change up.
//!
//! Every malformed case below panics. A build script that panics fails the build, which
//! is the loudest and earliest place to catch a workspace that says something the daemon
//! cannot honour.
//!
//! Format notes, verified against QLC+ 5.2.1:
//!
//!   * QLC+ 5 writes the workspace with a **default XML namespace**
//!     (`http://www.qlcplus.org/Workspace`). A lookup that does not account for it
//!     matches nothing, which reads as "empty workspace" and would yield a valid, empty,
//!     wrong table. Every lookup here therefore goes through `tag_name().name()`, which
//!     is the local name with the namespace already stripped, and a missing `<Engine>`
//!     or an empty patch is fatal rather than empty.
//!   * `<Address>` is **0-based**: DMX address 1 on the wire is `<Address>0</Address>`.
//!   * `<Universe>` is the 0-based index into the workspace's universe list, which is not
//!     the number on the wire. That one is the `universe` parameter of the E1.31 output
//!     patched to it in the `<InputOutputMap>`.
//!   * The E1.31 output describes the console's own transmission: where QLC+ sends when it
//!     takes the rig over. The rig has one universe and relays a takeover onto it, so the
//!     universe and the port that output names are the rig's own as well — the ones the
//!     daemon listens and sends on, and the ones a wireless fixture listens on. Where it
//!     unicasts is not the workspace's to decide: the rig's `clockwork.dot` says what address
//!     and port the brain's receiver binds, and a workspace that sends elsewhere fails the
//!     build.

mod calendar;
mod osc;

pub use calendar::{Day, calendar};
pub use osc::{is_shared, osc, shared};

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};

/// The daemon sends exactly one universe. In the workspace that is the universe at 0-based
/// index 0; what it is numbered on the wire is the workspace's to say.
const WORKSPACE_UNIVERSE_INDEX: u32 = 0;

/// The QLC+ plugin whose output parameters name the universe and the port.
const SACN_PLUGIN: &str = "E1.31";

/// The universe a rig lives on, the port it is carried over and the address the console
/// unicasts to, as the workspace's E1.31 output states them.
pub struct Sacn {
    pub universe: u16,
    pub port: u16,
    pub address: Ipv4Addr,
}

/// Where one patched fixture sits and what its channels are, for a build that is not the rig
/// but has to agree with it: firmware that is itself the fixture.
pub struct Addressed {
    /// The fixture's name in the workspace.
    pub name: String,
    /// The Rust constant that name becomes — the same one the rig's generated patch uses.
    pub ident: String,
    /// The `.qxf` it resolved through.
    pub definition: PathBuf,
    /// 1-based DMX start address, as it is on the wire.
    pub address: u16,
    pub channels: u16,
    /// The patched mode's channels, in mode order.
    pub fields: Vec<AddressedField>,
}

/// One channel of a patched fixture's mode, named as the rig's generated struct names it.
#[derive(PartialEq)]
pub struct AddressedField {
    /// The rig's field name.
    pub name: String,
    /// 0-based offset from the fixture's start address.
    pub offset: u16,
    /// The bands the definition declares, each with the identifier its constant gets.
    pub bands: Vec<Band>,
}

#[derive(PartialEq)]
pub struct Band {
    pub ident: String,
    pub min: u8,
    pub max: u8,
}

/// A workspace's addressing: the universe it is on, and every fixture patched into it, in
/// address order.
pub struct Addressing {
    pub sacn: Sacn,
    pub fixtures: Vec<Addressed>,
}

/// Slots in a DMX-512 universe. Spelled out rather than borrowed from the crate that
/// drives the wire: a build script may only use its build-dependencies, and pulling in a
/// serial-port crate to read one number from the protocol would be a poor trade.
const UNIVERSE_SLOTS: u32 = 512;

/// One row of the patch: what a QLC+ fixture ID means in absolute DMX slots.
struct Patched {
    name: String,
    /// The Rust type this fixture is an instance of, shared by every fixture patched to the
    /// same model and mode: three Yaras are three `Yara` constants, not three types.
    /// Assigned by `assign_type_names`, once the whole patch is known.
    type_name: String,
    manufacturer: String,
    model: String,
    mode: String,
    address: u32,
    channels: u32,
    /// The `.qxf` the fixture resolved through. Empty until `resolve_definitions` fills it in.
    definition: PathBuf,
    /// The mode's channels, resolved against the fixture definition, in mode order. Empty
    /// until `resolve_definitions` fills it in. This stays the wire's view of the fixture:
    /// one entry per DMX slot it occupies, whatever the generated struct groups together.
    resolved: Vec<ResolvedChannel>,
    /// The struct's fields, over the channels above. A fine channel has no field of its own
    /// — it belongs to the coarse channel it extends.
    fields: Vec<Field>,
}

/// One channel of a patched fixture's mode, resolved through its `.qxf`.
struct ResolvedChannel {
    /// The channel's name in the definition, for doc comments.
    name: String,
    /// Absolute 0-based slot.
    slot: u32,
    /// The channel's `Preset` attribute, if it has one.
    preset: Option<String>,
    /// The channel's QLC+ group: stated, or implied by its preset.
    group: String,
    /// The channel's `<Colour>`, for an intensity channel that names its colour without a
    /// preset.
    colour: Option<String>,
    /// What the definition says the channel does, band by band.
    capabilities: Vec<Capability>,
}

/// One field of the generated struct, over the channels it is made of.
enum Field {
    /// A channel that stands alone, at `resolved[index]`.
    Single { index: usize, name: String },
    /// A coarse channel and the fine channel extending it, as one 16-bit field.
    Pair {
        coarse: usize,
        fine: usize,
        name: String,
    },
}

impl Field {
    /// The index of the channel the field is named after, which carries its preset and its
    /// capabilities.
    fn head(&self) -> usize {
        match self {
            Field::Single { index, .. } => *index,
            Field::Pair { coarse, .. } => *coarse,
        }
    }

    fn name(&self) -> &str {
        match self {
            Field::Single { name, .. } | Field::Pair { name, .. } => name,
        }
    }

    fn set_name(&mut self, new: String) {
        match self {
            Field::Single { name, .. } | Field::Pair { name, .. } => *name = new,
        }
    }
}

/// One band of a channel's range, as the definition states it.
#[derive(Clone)]
struct Capability {
    min: u8,
    max: u8,
    preset: Option<String>,
    name: String,
}

/// A parsed `.qxf`: what each named channel is, and which channels each mode uses.
struct Definition {
    path: PathBuf,
    /// Channel name → what the definition says about it.
    channels: BTreeMap<String, ChannelDef>,
    /// Mode name → its channel names, in `Number` order.
    modes: BTreeMap<String, Vec<String>>,
}

/// One `<Channel>` of a definition.
struct ChannelDef {
    preset: Option<String>,
    group: String,
    colour: Option<String>,
    capabilities: Vec<Capability>,
}

impl Patched {
    /// Absolute 0-based slot for a fixture-relative channel offset. The inverse of the
    /// absolute slot a `qlc_plus::Channel` holds: QLC+ already stores the
    /// start address 0-based.
    fn slot(&self, offset: u32) -> u32 {
        self.address + offset
    }
}

/// Generates the `patch` module into `OUT_DIR` from one QLC+ workspace.
///
/// The fixture definitions are taken from the `fixtures/` directory beside the workspace,
/// which is one directory for every rig: a CLF Yara definition is the same object whichever
/// sculpture it hangs on. Each rig reads every definition and resolves only what its own
/// patch names.
///
/// The workspace's scenes and other functions are QLC+'s own, for a console that takes the
/// rig over, and are not read.
pub fn ingest(workspace: &Path, network: &Network) {
    let xml = read_workspace(workspace);
    let doc = parse_workspace(&xml, workspace);
    let engine = engine_of(&doc, workspace);

    let sacn = parse_sacn(engine, workspace);
    let dot = read_dot(network);
    check_console(&sacn, &dot, workspace, network);
    let mut patch = parse_patch(engine);

    // The workspace names a definition; the definition says what the channels mean. Both
    // are needed before a fixture can be given typed channels.
    resolve_definitions(&mut patch, &fixtures_dir(workspace));
    assign_type_names(&mut patch);

    // The generated file names the workspace it came from, so a stray copy found on its own
    // still says which rig it belongs to.
    let source = workspace
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| panic!("{} has no file name", workspace.display()));

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("rig.rs"), render_rig(&sacn, &patch, &dot, source, network)).unwrap();
}

/// Generates `network.rs` in `OUT_DIR` from the dot alone, for a service that is no rig and has
/// no workspace: `pub mod network`, holding `MQTT`, the broker its `mqtt` edge goes to, and
/// `OSC_BIND`, where its `osc` port binds. Read through `facts.py`, as [`ingest`] reads the
/// brain's.
pub fn network(network: &Network) {
    let clockwork = network
        .dot
        .parent()
        .unwrap_or_else(|| panic!("{} has no directory", network.dot.display()))
        .join("clockwork");
    for watched in [
        network.dot.to_path_buf(),
        clockwork.join("dot.py"),
        clockwork.join("pi_network.py"),
        clockwork.join("facts.py"),
    ] {
        println!("cargo:rerun-if-changed={}", watched.display());
    }
    let service = network.service.to_uppercase().replace('-', "_");
    let stdout = read_with(
        &clockwork.join("facts.py"),
        network.dot,
        &[
            network.device,
            &format!("{service}_MQTT_ADDRESS"),
            &format!("{service}_MQTT_PORT"),
            &format!("{service}_OSC_BIND_ADDRESS"),
            &format!("{service}_OSC_BIND_PORT"),
        ],
    );
    let values: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_once(' ').map(|(_, value)| value))
        .collect();
    let [mqtt_address, mqtt_port, osc_address, osc_port] = values[..] else {
        panic!("facts.py printed {stdout:?} for {}", network.dot.display());
    };
    let dot_name = network
        .dot
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| panic!("{} has no file name", network.dot.display()));
    let constant = |name: &str, what: &str, address: &str, port: &str| -> String {
        let address: Ipv4Addr = address
            .parse()
            .unwrap_or_else(|e| panic!("{name}'s address in {dot_name}: {e}"));
        let port: u16 = port
            .parse()
            .unwrap_or_else(|e| panic!("{name}'s port in {dot_name}: {e}"));
        let [a, b, c, d] = address.octets();
        format!(
            "/// {what}, as {dot_name} has it.\n\
             pub const {name}: core::net::SocketAddrV4 = \
             core::net::SocketAddrV4::new(core::net::Ipv4Addr::new({a}, {b}, {c}, {d}), {port});\n"
        )
    };
    let body = [
        constant(
            "MQTT",
            &format!("The broker the {}'s MQTT client connects to", network.service),
            mqtt_address,
            mqtt_port,
        ),
        constant(
            "OSC_BIND",
            &format!("Where the {}'s OSC receiver binds, its `osc` port", network.service),
            osc_address,
            osc_port,
        ),
    ]
    .join("\n");
    let mut out = String::new();
    writeln!(out, "// Generated from {dot_name}. Do not edit.").unwrap();
    writeln!(out).unwrap();
    write_module(&mut out, "network", &body);
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("network.rs"), out).unwrap();
}

/// Where the rig's brain sits in `clockwork.dot`, the rig's IP space: the file, the device it
/// runs on and its service's node on that device, as the dot names them.
pub struct Network<'a> {
    pub dot: &'a Path,
    /// The device's cluster name: `chaos_pi` for `subgraph cluster_chaos_pi`.
    pub device: &'a str,
    /// The service's node, without the device's prefix: `brain` for `chaos_pi_brain`.
    pub service: &'a str,
}

/// What the build reads from the dot, and no more: more is read as more comes to depend on it.
struct Dot {
    /// The address and port the brain's sACN receiver binds, its `sacn` port.
    sacn_bind: SocketAddrV4,
    /// The address and port the brain's OSC receiver binds, its `osc` port.
    osc_bind: SocketAddrV4,
    /// Every fixture the brain sends its universe to, one per `sacn` edge from it.
    sacn_recipients: Vec<SocketAddrV4>,
    /// Everything the brain sends its own OSC to, one per `osc` edge from it.
    osc_recipients: Vec<SocketAddrV4>,
}

/// The dot's reader, `clockwork/dot.py`, beside the dot; `facts.py` prints what it works out.
/// One reader for the Pis' deploys and this build, so both refuse the same files, rather than
/// a second parser here that would have to fail exactly where it does.
fn read_dot(network: &Network) -> Dot {
    let clockwork = network
        .dot
        .parent()
        .unwrap_or_else(|| panic!("{} has no directory", network.dot.display()))
        .join("clockwork");
    for watched in [
        network.dot.to_path_buf(),
        clockwork.join("dot.py"),
        clockwork.join("pi_network.py"),
        clockwork.join("facts.py"),
        clockwork.join("recipients.py"),
    ] {
        println!("cargo:rerun-if-changed={}", watched.display());
    }
    let run = |script: &str, args: &[&str]| read_with(&clockwork.join(script), network.dot, args);

    let service = network.service.to_uppercase().replace('-', "_");
    let names = [
        format!("{service}_SACN_BIND_ADDRESS"),
        format!("{service}_SACN_BIND_PORT"),
        format!("{service}_OSC_BIND_ADDRESS"),
        format!("{service}_OSC_BIND_PORT"),
    ];
    let mut args = vec![network.device];
    args.extend(names.iter().map(String::as_str));
    let stdout = run("facts.py", &args);
    let facts: BTreeMap<&str, &str> = stdout
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    let fact = |name: &str| -> &str {
        facts
            .get(name)
            .unwrap_or_else(|| panic!("facts.py printed no {name} for {}", network.dot.display()))
    };
    let socket = |address: &str, port: &str| -> SocketAddrV4 {
        let address: Ipv4Addr = fact(address)
            .parse()
            .unwrap_or_else(|e| panic!("{address} in {}: {e}", network.dot.display()));
        let port: u16 = fact(port)
            .parse()
            .unwrap_or_else(|e| panic!("{port} in {}: {e}", network.dot.display()));
        SocketAddrV4::new(address, port)
    };
    // The service's node is its device's name and its own, as the dot names nodes.
    let node = format!("{}_{}", network.device, network.service);
    let recipients = |port: &str| -> Vec<SocketAddrV4> {
        run("recipients.py", &[&node, port])
            .lines()
            .map(|line| {
                line.parse().unwrap_or_else(|e| {
                    panic!(
                        "recipients.py printed {line:?} for {}: {e}",
                        network.dot.display()
                    )
                })
            })
            .collect()
    };
    Dot {
        sacn_bind: socket(&names[0], &names[1]),
        osc_bind: socket(&names[2], &names[3]),
        sacn_recipients: recipients("sacn"),
        osc_recipients: recipients("osc"),
    }
}

/// Runs one of the Python readers in `clockwork/` on `file`, and returns what it prints. The
/// readers are shared with the Pis' deploys, so every build refuses the same
/// files; a file a reader refuses fails this build with its message.
fn read_with(reader: &Path, file: &Path, args: &[&str]) -> String {
    // -I, so nothing in the environment or the working directory changes what runs.
    let output = std::process::Command::new("python3")
        .arg("-I")
        .arg(reader)
        .arg(file)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run python3 to read {}: {e}", file.display()));
    if !output.status.success() {
        panic!(
            "reading {} failed:\n{}",
            file.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    String::from_utf8(output.stdout)
        .unwrap_or_else(|e| panic!("{} printed no UTF-8: {e}", reader.display()))
}

/// The console's E1.31 output has to unicast where the brain's receiver binds. The dot says
/// where that is; the workspace only has to agree, and QLC+ has no way to learn it but by hand.
fn check_console(sacn: &Sacn, dot: &Dot, workspace: &Path, network: &Network) {
    let console = SocketAddrV4::new(sacn.address, sacn.port);
    if console != dot.sacn_bind {
        panic!(
            "the {SACN_PLUGIN} output in {} unicasts to {console}, but {} has the {} on {} \
             binding its sACN receiver at {}. Set the output's unicast address and port to \
             that in QLC+ and save.",
            workspace.display(),
            network.dot.display(),
            network.service,
            network.device,
            dot.sacn_bind,
        );
    }
}

/// Reads one QLC+ workspace for its addressing and its fixtures' channels, and generates
/// nothing.
///
/// For a build that has to agree with the rig about a fixture without being the rig:
/// firmware that is itself a patched fixture, and needs its own address and what its channels
/// mean. It goes through the same patch and definition checks as [`ingest`], so both builds
/// refuse the same workspaces.
pub fn addressing(workspace: &Path) -> Addressing {
    let xml = read_workspace(workspace);
    let doc = parse_workspace(&xml, workspace);
    let engine = engine_of(&doc, workspace);

    let sacn = parse_sacn(engine, workspace);
    let mut patch = parse_patch(engine);
    resolve_definitions(&mut patch, &fixtures_dir(workspace));
    let mut fixtures: Vec<Addressed> = patch
        .into_values()
        .map(|fixture| {
            let mut fields = Vec::new();
            for field in &fixture.fields {
                let (head, fine) = match field {
                    Field::Single { index, .. } => (*index, None),
                    Field::Pair { coarse, fine, .. } => (*coarse, Some(*fine)),
                };
                let bands = fixture.resolved[head]
                    .capabilities
                    .iter()
                    .map(|capability| Band {
                        ident: ident_of(&capability.name),
                        min: capability.min,
                        max: capability.max,
                    })
                    .collect();
                // Offsets fit: `parse_patch` holds every fixture inside the universe.
                let offset = |index: usize| (fixture.resolved[index].slot - fixture.address) as u16;
                fields.push(AddressedField {
                    name: field.name().to_string(),
                    offset: offset(head),
                    bands,
                });
                if let Some(fine) = fine {
                    fields.push(AddressedField {
                        name: format!("{}_fine", field.name()),
                        offset: offset(fine),
                        bands: Vec::new(),
                    });
                }
            }
            Addressed {
                ident: ident_of(&fixture.name),
                name: fixture.name,
                definition: fixture.definition,
                address: (fixture.address + 1) as u16,
                channels: fixture.channels as u16,
                fields,
            }
        })
        .collect();
    fixtures.sort_by_key(|fixture| fixture.address);

    Addressing { sacn, fixtures }
}

/// The definitions directory beside a workspace, watched for changes.
fn fixtures_dir(workspace: &Path) -> PathBuf {
    let dir = workspace
        .parent()
        .unwrap_or_else(|| panic!("{} has no parent directory", workspace.display()))
        .join("fixtures");
    println!("cargo:rerun-if-changed={}", dir.display());
    dir
}

fn read_workspace(workspace: &Path) -> String {
    println!("cargo:rerun-if-changed={}", workspace.display());

    fs::read_to_string(workspace).unwrap_or_else(|e| {
        panic!(
            "cannot read the QLC+ workspace at {}: {e}\n\
             The rig's patch comes from that file, at the root of the repository.",
            workspace.display()
        )
    })
}

fn parse_workspace<'a>(xml: &'a str, workspace: &Path) -> roxmltree::Document<'a> {
    // QLC+ writes a `<!DOCTYPE Workspace>` declaration, and roxmltree rejects any DTD by
    // default as a hardening measure. Allowing it is safe here: the DTD is an empty
    // internal subset that declares no entities, and roxmltree keeps its billion-laughs
    // protection regardless.
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(xml, options)
        .unwrap_or_else(|e| panic!("{} is not valid XML: {e}", workspace.display()))
}

fn engine_of<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
    workspace: &Path,
) -> roxmltree::Node<'a, 'input> {
    doc.root_element()
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "Engine")
        .unwrap_or_else(|| {
            panic!(
                "{} has no <Engine> element — is it a QLC+ workspace?",
                workspace.display()
            )
        })
}

/// Reads the universe and the port off the E1.31 output patched to the rig's universe.
fn parse_sacn(engine: roxmltree::Node, workspace: &Path) -> Sacn {
    fn child<'a, 'input>(
        node: roxmltree::Node<'a, 'input>,
        name: &str,
    ) -> Option<roxmltree::Node<'a, 'input>> {
        node.children()
            .find(|child| child.is_element() && child.tag_name().name() == name)
    }

    let universe = child(engine, "InputOutputMap")
        .and_then(|map| {
            map.children().find(|node| {
                node.is_element()
                    && node.tag_name().name() == "Universe"
                    && node.attribute("ID") == Some(&WORKSPACE_UNIVERSE_INDEX.to_string())
            })
        })
        .unwrap_or_else(|| {
            panic!(
                "{} has no <Universe ID=\"{WORKSPACE_UNIVERSE_INDEX}\"> in its \
                 <InputOutputMap>, so nothing says which universe the rig is on.",
                workspace.display()
            )
        });
    // QLC+ patches a universe to several outputs, each its own `<Output>`, in any order: the
    // E1.31 one is found among them, not assumed first. Two would be two sets of parameters,
    // and which the rig is on is not a guess the build makes.
    let mut sacn_outputs = universe.children().filter(|node| {
        node.is_element()
            && node.tag_name().name() == "Output"
            && node.attribute("Plugin") == Some(SACN_PLUGIN)
    });
    let sacn_output = sacn_outputs.next();
    if sacn_outputs.next().is_some() {
        panic!(
            "the first universe of {} has more than one {SACN_PLUGIN} output, and the universe \
             number and the port come from that output. Keep one in QLC+'s Inputs/Outputs tab.",
            workspace.display()
        );
    }
    let parameters = sacn_output
        .and_then(|output| child(output, "PluginParameters"))
        .unwrap_or_else(|| {
            panic!(
                "the first universe of {} has no {SACN_PLUGIN} output. The universe number \
                 and the port come from that output, so patch one in QLC+'s Inputs/Outputs \
                 tab and set its parameters there.",
                workspace.display()
            )
        });

    let parameter = |attribute: &str| -> &str {
        parameters
            .attribute(attribute)
            .unwrap_or_else(|| {
                panic!(
                    "the {SACN_PLUGIN} output in {} has no `{attribute}` parameter. Set it \
                     in the output's configuration in QLC+ and save.",
                    workspace.display()
                )
            })
            .trim()
    };
    let number = |attribute: &str| -> u16 {
        parameter(attribute).parse().unwrap_or_else(|e| {
            panic!(
                "the {SACN_PLUGIN} output in {} has a non-numeric `{attribute}`: {e}",
                workspace.display()
            )
        })
    };

    // The daemon's receiver binds the address the console unicasts to and joins no group, so
    // a console set to multicast would be sending where nothing listens.
    if parameter("multicast") != "0" {
        panic!(
            "the {SACN_PLUGIN} output in {} is set to multicast. The daemon only receives a \
             console by unicast; untick Multicast in the output's configuration in QLC+ and \
             give it the daemon's address.",
            workspace.display()
        );
    }

    let sacn = Sacn {
        universe: number("universe"),
        port: number("ucastPort"),
        address: parameter("ucastIP").parse().unwrap_or_else(|e| {
            panic!(
                "the {SACN_PLUGIN} output in {} has a `ucastIP` that is not an IPv4 \
                 address: {e}",
                workspace.display()
            )
        }),
    };
    // E1.31 §9.1.1 reserves universe 0 and everything from 64000 up.
    if !(1..=63999).contains(&sacn.universe) {
        panic!(
            "the {SACN_PLUGIN} output in {} is set to universe {}, outside the 1–63999 \
             sACN allows.",
            workspace.display(),
            sacn.universe
        );
    }
    if sacn.port == 0 {
        panic!(
            "the {SACN_PLUGIN} output in {} is set to port 0.",
            workspace.display()
        );
    }
    sacn
}

/// Renders the whole of a rig's generated half, the patch and the network, as one file
/// included at the rig crate's root.
fn render_rig(
    sacn: &Sacn,
    patch: &BTreeMap<u32, Patched>,
    dot: &Dot,
    source: &str,
    network: &Network,
) -> String {
    let dot_name = network
        .dot
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| panic!("{} has no file name", network.dot.display()));
    let mut out = String::new();
    writeln!(out, "// Generated from {source} and {dot_name}. Do not edit.").unwrap();
    writeln!(out).unwrap();
    write_module(&mut out, "patch", &render_patch(sacn, patch));
    write_module(&mut out, "network", &render_network(dot, dot_name, network));
    out
}

/// The addresses the brain needs that are not the console's, from the dot.
fn render_network(dot: &Dot, dot_name: &str, network: &Network) -> String {
    let mut out = String::new();
    let [a, b, c, d] = dot.osc_bind.ip().octets();
    writeln!(
        out,
        "/// Where the {}'s OSC receiver binds, its `osc` port as {dot_name} has it.",
        network.service
    )
    .unwrap();
    writeln!(
        out,
        "pub const OSC_BIND: core::net::SocketAddrV4 = \
         core::net::SocketAddrV4::new(core::net::Ipv4Addr::new({a}, {b}, {c}, {d}), {});",
        dot.osc_bind.port()
    )
    .unwrap();
    writeln!(out).unwrap();
    writeln!(
        out,
        "/// Every fixture the {} sends its universe to by unicast, as {dot_name} has it.",
        network.service
    )
    .unwrap();
    write_sockets(&mut out, "SACN_RECIPIENTS", &dot.sacn_recipients);
    writeln!(out).unwrap();
    writeln!(
        out,
        "/// Everything the {} sends its own OSC to, as {dot_name} has it.",
        network.service
    )
    .unwrap();
    write_sockets(&mut out, "OSC_RECIPIENTS", &dot.osc_recipients);
    out
}

fn write_sockets(out: &mut String, name: &str, sockets: &[SocketAddrV4]) {
    writeln!(out, "pub const {name}: &[core::net::SocketAddrV4] = &[").unwrap();
    for socket in sockets {
        let [a, b, c, d] = socket.ip().octets();
        writeln!(
            out,
            "    core::net::SocketAddrV4::new(core::net::Ipv4Addr::new({a}, {b}, {c}, {d}), {}),",
            socket.port()
        )
        .unwrap();
    }
    writeln!(out, "];").unwrap();
}

/// Wraps a rendered body in `pub mod <name> { … }`, indenting it so the generated file still
/// reads like Rust when someone opens it under `target/`.
fn write_module(out: &mut String, name: &str, body: &str) {
    writeln!(out, "pub mod {name} {{").unwrap();
    for line in body.lines() {
        if line.is_empty() {
            writeln!(out).unwrap();
        } else {
            writeln!(out, "    {line}").unwrap();
        }
    }
    writeln!(out, "}}").unwrap();
    writeln!(out).unwrap();
}

/// Loads every `.qxf` in `dir`, keyed by manufacturer and model.
fn load_definitions(dir: &Path) -> BTreeMap<(String, String), Definition> {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| {
        panic!(
            "cannot read the fixture definitions at {}: {e}\n\
             Every fixture patched in the workspace needs its .qxf committed there — the \
             Pi has no QLC+ installed to borrow them from.",
            dir.display()
        )
    });

    let mut definitions = BTreeMap::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("qxf") {
            continue;
        }

        let xml = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        let doc = roxmltree::Document::parse_with_options(&xml, options)
            .unwrap_or_else(|e| panic!("{} is not valid XML: {e}", path.display()));
        let root = doc.root_element();

        let text = |name: &str| -> String {
            root.children()
                .find(|n| n.is_element() && n.tag_name().name() == name)
                .and_then(|n| n.text())
                .unwrap_or_else(|| panic!("{} has no <{name}>", path.display()))
                .trim()
                .to_string()
        };
        let manufacturer = text("Manufacturer");
        let model = text("Model");

        let mut channels = BTreeMap::new();
        for channel in root
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "Channel")
        {
            let name = channel
                .attribute("Name")
                .unwrap_or_else(|| panic!("{}: a <Channel> has no Name", path.display()))
                .trim()
                .to_string();

            // A channel either carries a Preset and no capabilities, or spells its bands
            // out. Both forms say what the channel does; only the second says where.
            let mut capabilities = Vec::new();
            for capability in channel
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "Capability")
            {
                let bound = |attribute: &str| -> u8 {
                    capability
                        .attribute(attribute)
                        .unwrap_or_else(|| {
                            panic!(
                                "{}: a <Capability> of {name:?} has no {attribute}",
                                path.display()
                            )
                        })
                        .trim()
                        .parse()
                        .unwrap_or_else(|e| {
                            panic!(
                                "{}: {name:?} has a <Capability> with a non-byte {attribute}: {e}",
                                path.display()
                            )
                        })
                };
                let (min, max) = (bound("Min"), bound("Max"));
                if min > max {
                    panic!(
                        "{}: {name:?} has a <Capability> running {min}..{max}, backwards",
                        path.display()
                    );
                }
                capabilities.push(Capability {
                    min,
                    max,
                    preset: capability.attribute("Preset").map(str::to_string),
                    name: capability.text().unwrap_or_default().trim().to_string(),
                });
            }

            let element_text = |tag: &str| {
                channel
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == tag)
                    .and_then(|n| n.text())
                    .map(|text| text.trim().to_string())
            };
            let preset = channel.attribute("Preset").map(str::to_string);
            // QLC+ writes a preset channel without a `<Group>`: the preset implies it.
            let group = element_text("Group")
                .or_else(|| preset.as_deref().and_then(group_of_preset).map(str::to_string))
                .unwrap_or_else(|| {
                    panic!(
                        "{}: channel {name:?} has neither a <Group> nor a preset that implies one",
                        path.display()
                    )
                });

            channels.insert(
                name,
                ChannelDef {
                    preset,
                    group,
                    colour: element_text("Colour"),
                    capabilities,
                },
            );
        }

        let mut modes = BTreeMap::new();
        for mode in root
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "Mode")
        {
            let name = mode
                .attribute("Name")
                .unwrap_or_else(|| panic!("{}: a <Mode> has no Name", path.display()))
                .trim()
                .to_string();
            // A mode lists its channels with an explicit Number; sort by it rather than
            // trusting document order, because the offset is what addresses the slot.
            let mut numbered: Vec<(u32, String)> = mode
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "Channel")
                .map(|n| {
                    let number = n
                        .attribute("Number")
                        .unwrap_or_else(|| {
                            panic!("{}: mode {name:?} has a <Channel> with no Number", path.display())
                        })
                        .parse()
                        .unwrap_or_else(|e| panic!("{}: bad Channel Number: {e}", path.display()));
                    (number, n.text().unwrap_or_default().trim().to_string())
                })
                .collect();
            numbered.sort_by_key(|(number, _)| *number);
            modes.insert(name, numbered.into_iter().map(|(_, name)| name).collect());
        }

        if let Some(previous) = definitions.insert(
            (manufacturer.clone(), model.clone()),
            Definition { path: path.clone(), channels, modes },
        ) {
            panic!(
                "{manufacturer} {model} is defined twice: {} and {}",
                previous.path.display(),
                path.display()
            );
        }
    }
    definitions
}

/// Resolves every patched fixture against its definition, filling in typed channels.
fn resolve_definitions(patch: &mut BTreeMap<u32, Patched>, dir: &Path) {
    let definitions = load_definitions(dir);

    for fixture in patch.values_mut() {
        let key = (fixture.manufacturer.clone(), fixture.model.clone());
        let definition = definitions.get(&key).unwrap_or_else(|| {
            let mut known: Vec<String> = definitions
                .keys()
                .map(|(m, model)| format!("{m} / {model}"))
                .collect();
            known.sort();
            panic!(
                "no fixture definition for {} / {} (patched as {:?}).\n\
                 {} holds: {}\n\
                 Export the .qxf from QLC+ into that directory and commit it — the build \
                 reads definitions from there alone, never from QLC+'s library.",
                fixture.manufacturer,
                fixture.model,
                fixture.name,
                dir.display(),
                if known.is_empty() { "nothing".into() } else { known.join(", ") },
            )
        });

        let mode = definition.modes.get(&fixture.mode).unwrap_or_else(|| {
            let mut known: Vec<&str> = definition.modes.keys().map(String::as_str).collect();
            known.sort();
            panic!(
                "{} / {} has no mode {:?} (patched as {:?}). {} defines: {}",
                fixture.manufacturer,
                fixture.model,
                fixture.mode,
                fixture.name,
                definition.path.display(),
                known.join(", "),
            )
        });

        // The workspace stores the channel count too. QLC+ derives it from the mode, so a
        // mismatch means the workspace was hand-edited into disagreeing with the
        // definition — exactly the drift this resolution exists to catch.
        if mode.len() as u32 != fixture.channels {
            panic!(
                "{:?} is patched as {} channels but mode {:?} of {} / {} has {}. \
                 Re-pick the mode in QLC+'s Fixture Manager so the two agree.",
                fixture.name,
                fixture.channels,
                fixture.mode,
                fixture.manufacturer,
                fixture.model,
                mode.len(),
            )
        }

        let resolved: Vec<ResolvedChannel> = mode
            .iter()
            .enumerate()
            .map(|(offset, channel_name)| {
                let channel = definition.channels.get(channel_name).unwrap_or_else(|| {
                    panic!(
                        "{}: mode {:?} lists a channel {channel_name:?} the definition does \
                         not declare",
                        definition.path.display(),
                        fixture.mode,
                    )
                });
                ResolvedChannel {
                    name: channel_name.clone(),
                    slot: fixture.slot(offset as u32),
                    preset: channel.preset.clone(),
                    group: channel.group.clone(),
                    colour: channel.colour.clone(),
                    capabilities: channel.capabilities.clone(),
                }
            })
            .collect();

        let mut fields = pair_fine_channels(
            &resolved,
            &format!("{}: mode {:?}", definition.path.display(), fixture.mode),
        );

        // Prefer the preset's role as the field name — a channel named "R" carrying
        // IntensityRed still becomes `red`. Channels QLC+ gives no preset (wheels, gobos,
        // maintenance) fall back to their own name.
        for field in fields.iter_mut() {
            let channel = &resolved[field.head()];
            let name = role_of(channel.preset.as_deref())
                .map(str::to_string)
                .unwrap_or_else(|| field_of(&channel.name));
            field.set_name(name);
        }

        // Two channels can share a preset — pixel-mapped modes give every cell an
        // IntensityRed. Where that happens the role is not a unique name, so fall back to
        // the channel names, which QLC+ does keep distinct within a mode.
        let clashes: Vec<String> = fields
            .iter()
            .filter(|f| fields.iter().filter(|o| o.name() == f.name()).count() > 1)
            .map(|f| f.name().to_string())
            .collect();
        for field in fields.iter_mut() {
            if clashes.contains(&field.name().to_string()) {
                let name = field_of(&resolved[field.head()].name);
                field.set_name(name);
            }
        }
        for (index, field) in fields.iter().enumerate() {
            if let Some(other) = fields[..index].iter().find(|o| o.name() == field.name()) {
                panic!(
                    "{:?}: channels {:?} and {:?} both map to the field `{}`. Rename one in {}.",
                    fixture.name,
                    resolved[other.head()].name,
                    resolved[field.head()].name,
                    field.name(),
                    definition.path.display(),
                );
            }
        }

        fixture.definition = definition.path.clone();
        fixture.resolved = resolved;
        fixture.fields = fields;
    }
}

/// Groups a mode's channels into the fields the generated struct gets, folding every fine
/// channel into the coarse one it extends.
///
/// The pairing is read off the presets rather than the channel names: QLC+ spells a fine
/// channel as its coarse preset with `Fine` on the end, across every attribute that has one,
/// so this holds for a dimmer or a colour wheel as much as for pan. Names are no use for it
/// — "Pan Fine", "Pan fine" and "PAN FINE" are all real, and a definition is free to call it
/// something else entirely.
///
/// A fine channel whose coarse partner is not in the same mode keeps a field of its own. It
/// is then an 8-bit channel that happens to be called fine, which is what the definition
/// said, and the alternative is a build that fails on a fixture that works.
///
/// Which channel comes first in the mode does not matter. Definitions conventionally list a
/// coarse channel and then its fine one, but nothing enforces that, and a pairing that only
/// looked forward would fold a channel it had already emitted a field for.
///
/// A mode that repeats a preset, one cell after another in a pixel mode, pairs the first
/// coarse channel with the first fine one, the second with the second, and so on. With as many
/// fine channels as coarse ones that is the only reading; with any other count of both, which
/// fine channel extends which coarse one is a guess, and the build fails naming the preset.
fn pair_fine_channels(resolved: &[ResolvedChannel], mode: &str) -> Vec<Field> {
    // Each preset's channels in mode order, and each fine preset's channels by the coarse
    // preset they extend.
    let mut coarse_of_preset: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut fine_of_preset: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, channel) in resolved.iter().enumerate() {
        let Some(preset) = channel.preset.as_deref() else {
            continue;
        };
        match preset.strip_suffix("Fine").filter(|coarse| !coarse.is_empty()) {
            Some(coarse) => fine_of_preset.entry(coarse).or_default().push(index),
            None => coarse_of_preset.entry(preset).or_default().push(index),
        }
    }

    let mut fine_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (preset, fines) in &fine_of_preset {
        let coarses = coarse_of_preset.get(preset).map_or(&[][..], Vec::as_slice);
        if coarses.is_empty() {
            continue;
        }
        if coarses.len() != fines.len() {
            panic!(
                "{mode} has {} channels with preset {preset} and {} with {preset}Fine, so \
                 which fine channel extends which cannot be told. Give each coarse channel \
                 its fine one, or none.",
                coarses.len(),
                fines.len(),
            );
        }
        fine_of.extend(coarses.iter().copied().zip(fines.iter().copied()));
    }
    let folded: BTreeSet<usize> = fine_of.values().copied().collect();

    // Fields land in the order the mode puts the *coarse* channel, which is the order the
    // fixture's manual lists them in.
    (0..resolved.len())
        .filter(|index| !folded.contains(index))
        .map(|index| match fine_of.get(&index) {
            Some(&fine) => Field::Pair {
                coarse: index,
                fine,
                name: String::new(),
            },
            None => Field::Single {
                index,
                name: String::new(),
            },
        })
        .collect()
}

/// Names the Rust type each fixture is an instance of.
///
/// The type describes a *kind* of fixture, so it comes from the model — every Yara in the
/// patch is a `Yara`, however many there are. A model patched in two different modes is two
/// different shapes, though, so those get the mode appended to tell them apart; the common
/// case of one mode per model keeps the short name.
fn assign_type_names(patch: &mut BTreeMap<u32, Patched>) {
    let mut modes_per_model: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for fixture in patch.values() {
        modes_per_model
            .entry(&fixture.model)
            .or_default()
            .insert(&fixture.mode);
    }
    let ambiguous: BTreeSet<String> = modes_per_model
        .iter()
        .filter(|(_, modes)| modes.len() > 1)
        .map(|(model, _)| (*model).to_string())
        .collect();

    let mut named: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    for fixture in patch.values_mut() {
        let mut type_name = type_name_of(&fixture.model);
        if ambiguous.contains(&fixture.model) {
            type_name.push_str(&type_name_of(&fixture.mode));
        }
        if !type_name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            panic!(
                "model {:?} does not yield a usable Rust type name (got {type_name:?}). \
                 Rename the model in its .qxf to something starting with a letter.",
                fixture.model,
            );
        }

        // Two different models can still collide once punctuation is stripped, and so can two
        // manufacturers' models of one name. Catch it here rather than emit a file that fails
        // to compile for a reason nobody can read.
        let shape = (
            fixture.manufacturer.clone(),
            fixture.model.clone(),
            fixture.mode.clone(),
        );
        match named.get(&type_name) {
            Some(other) if *other != shape => panic!(
                "{} {} {:?} and {} {} {:?} both map to the Rust type `{type_name}`. \
                 Rename one model in its .qxf.",
                other.0, other.1, other.2, fixture.manufacturer, fixture.model, fixture.mode,
            ),
            _ => {
                named.insert(type_name.clone(), shape);
            }
        }
        fixture.type_name = type_name;
    }
}

/// The field name a QLC+ preset earns, for the Intensity family — the roles a colour-mixing
/// fixture is built from. `None` means the channel is named after itself instead.
///
/// Everything else QLC+ can express (colour wheels, gobos, strobes, maintenance channels) is
/// deliberately unmapped: those are indexed bands rather than continuous levels, so naming
/// one `red` would be a lie. They keep their own channel name as the field.
fn role_of(preset: Option<&str>) -> Option<&'static str> {
    match preset {
        Some("IntensityMasterDimmer") => Some("dimmer"),
        Some("IntensityDimmer") => Some("intensity"),
        Some("IntensityRed") => Some("red"),
        Some("IntensityGreen") => Some("green"),
        Some("IntensityBlue") => Some("blue"),
        Some("IntensityWhite") => Some("white"),
        Some("IntensityAmber") => Some("amber"),
        Some("IntensityUV") => Some("uv"),
        Some("IntensityCyan") => Some("cyan"),
        Some("IntensityMagenta") => Some("magenta"),
        Some("IntensityYellow") => Some("yellow"),
        Some("IntensityHue") => Some("hue"),
        Some("IntensitySaturation") => Some("saturation"),
        Some("IntensityValue") => Some("value"),
        Some("IntensityLightness") => Some("lightness"),
        _ => None,
    }
}

/// The group a channel preset implies, as QLC+ assigns it: the preset's attribute is its
/// leading word, and only position splits into two groups.
fn group_of_preset(preset: &str) -> Option<&'static str> {
    let group = match preset {
        "NoFunction" => "Nothing",
        p if p.starts_with("PositionPan") || p.starts_with("PositionXAxis") => "Pan",
        p if p.starts_with("PositionTilt") || p.starts_with("PositionYAxis") => "Tilt",
        p if p.starts_with("Intensity") => "Intensity",
        p if p.starts_with("Color") => "Colour",
        p if p.starts_with("Speed") => "Speed",
        p if p.starts_with("Gobo") => "Gobo",
        p if p.starts_with("Shutter") => "Shutter",
        p if p.starts_with("Beam") => "Beam",
        p if p.starts_with("Prism") => "Prism",
        _ => return None,
    };
    Some(group)
}

/// Intensity-group presets for which zero is not dark: hue and saturation pick a colour, and
/// subtractive cyan, magenta and yellow at zero let the whole beam through.
const NOT_DARK_AT_ZERO: [&str; 5] = [
    "IntensityHue",
    "IntensitySaturation",
    "IntensityCyan",
    "IntensityMagenta",
    "IntensityYellow",
];

/// The value the e-stop holds one channel at, and why; `None` where it holds the channel at
/// whatever it last carried. Panics, naming the band to add, where the rule calls for a value
/// the definition does not state: a guessed stop value is exactly the one that turns out to
/// be a visible event.
///
/// The order matters. Intensity comes first, so light is never mistaken for anything else.
/// Rotation comes before the groups, because a spinning wheel or motor can sit in any of
/// them and stopping it beats whatever its group would do.
fn stop_override(fixture: &Patched, channel: &ResolvedChannel) -> Option<(u8, String)> {
    let band = |preset: &str| {
        channel
            .capabilities
            .iter()
            .find(|capability| capability.preset.as_deref() == Some(preset))
            .map(|capability| (capability.min, capability.name.clone()))
    };
    let missing = |wanted: &str| -> ! {
        panic!(
            "{:?}: channel {:?} of {} is in the {} group, which the e-stop sends to its {wanted} \
             band, and it declares none. Mark that band with its preset in the .qxf.",
            fixture.name,
            channel.name,
            fixture.definition.display(),
            channel.group,
        )
    };

    let coarse = channel.preset.as_deref().map(|p| p.strip_suffix("Fine").unwrap_or(p));
    if channel.group == "Intensity" {
        let subtractive = matches!(channel.colour.as_deref(), Some("Cyan" | "Magenta" | "Yellow"));
        let not_dark = coarse.is_some_and(|p| NOT_DARK_AT_ZERO.contains(&p)) || (coarse.is_none() && subtractive);
        return (!not_dark).then(|| (0, "blackout".to_string()));
    }
    if let Some(stop) = band("RotationStop") {
        return Some(stop);
    }
    match channel.group.as_str() {
        "Shutter" if coarse.is_some_and(|p| p.starts_with("ShutterIris")) => None,
        // Closed where the shutter has it, otherwise open: the light is already dark, and
        // what matters is that the strobe stops.
        "Shutter" => Some(
            band("ShutterClose")
                .or_else(|| band("ShutterOpen"))
                .unwrap_or_else(|| missing("ShutterClose or ShutterOpen")),
        ),
        "Effect" | "Maintenance" => Some(band("NoFunction").unwrap_or_else(|| missing("NoFunction"))),
        _ => None,
    }
}

/// Renders the e-stop's mask: one override per channel it overrides, in address order. Every
/// channel not listed is held.
///
/// Channels are written as paths into the instance constants, like the patch table, so the
/// mask carries no slot numbers of its own to disagree with them.
fn render_stop(out: &mut String, fixtures: &[&Patched]) {
    writeln!(out, "use cortex::estop::StopOverride;").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "/// What the e-stop overrides in the frame it holds. Every channel not listed is held.").unwrap();
    writeln!(out, "pub static STOP: &[StopOverride] = &[").unwrap();
    for fixture in fixtures {
        writeln!(out, "    // {}", fixture.name).unwrap();
        let instance = ident_of(&fixture.name);
        for field in &fixture.fields {
            let channel = &fixture.resolved[field.head()];
            let Some((value, why)) = stop_override(fixture, channel) else {
                continue;
            };
            let path = format!("{instance}.{}", field.name());
            let mut row = |path: &str, value: u8, comment: &str| {
                writeln!(out, "    StopOverride {{ channel: {path}, value: {value} }}, // {comment}").unwrap();
            };
            match field {
                Field::Single { .. } => row(&path, value, &format!("{} — {why}", channel.name)),
                // The band states the coarse value only, so the fine half goes to the band's
                // own start; blackout is zero in both halves.
                Field::Pair { .. } => {
                    row(&format!("{path}.coarse"), value, &format!("{} — {why}", channel.name));
                    row(&format!("{path}.fine"), 0, &format!("{} fine", channel.name));
                }
            }
        }
    }
    writeln!(out, "];").unwrap();
    writeln!(out).unwrap();
}

/// Turns a channel name into a Rust field name: "Gobo rotation" → `gobo_rotation`.
fn field_of(name: &str) -> String {
    let mut field = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            field.push(c.to_ascii_lowercase());
        } else if !field.ends_with('_') && !field.is_empty() {
            field.push('_');
        }
    }
    while field.ends_with('_') {
        field.pop();
    }
    // A field may not start with a digit, and may not be a keyword. Both are rare enough
    // in channel names that a prefix is friendlier than refusing to build.
    if field.starts_with(|c: char| c.is_ascii_digit()) {
        field.insert(0, 'c');
    }
    if RUST_KEYWORDS.contains(&field.as_str()) {
        field.push('_');
    }
    field
}

/// Keywords a channel name could plausibly collide with — "Move" and "Loop" are real
/// channel names on moving heads.
const RUST_KEYWORDS: [&str; 12] = [
    "move", "loop", "type", "ref", "box", "match", "where", "in", "fn", "mod", "self", "static",
];

/// Turns a QLC+ fixture name into a Rust constant identifier: "Yara 1" → `YARA_1`.
///
/// The name the operator types into QLC+ is the name the daemon knows the fixture by, so
/// this mapping has to be total and collision-free — `parse_patch` rejects any name that
/// does not survive it.
fn ident_of(name: &str) -> String {
    let mut ident = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            ident.push(c.to_ascii_uppercase());
        } else if !ident.ends_with('_') && !ident.is_empty() {
            ident.push('_');
        }
    }
    while ident.ends_with('_') {
        ident.pop();
    }
    ident
}

/// Turns free text into a Rust type name: "Yara" → `Yara`, "Space-4 Laser" → `Space4Laser`.
/// The caller checks the result is a usable identifier.
fn type_name_of(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + &chars.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect()
}

/// Builds the fixture ID → patch-row table from the `<Fixture>` elements.
fn parse_patch(engine: roxmltree::Node) -> BTreeMap<u32, Patched> {
    // Annotated because the collision check below reads the map before anything is inserted.
    let mut patch: BTreeMap<u32, Patched> = BTreeMap::new();

    for element in engine
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "Fixture")
    {
        let field = |name: &str| -> String {
            element
                .children()
                .find(|node| node.is_element() && node.tag_name().name() == name)
                .and_then(|node| node.text())
                .unwrap_or_else(|| panic!("a <Fixture> in the workspace is missing <{name}>"))
                .trim()
                .to_string()
        };
        let number = |name: &str| -> u32 {
            field(name)
                .parse()
                .unwrap_or_else(|e| panic!("<Fixture> has a non-numeric <{name}>: {e}"))
        };

        let id = number("ID");
        let name = field("Name");
        let universe = number("Universe");
        let address = number("Address");
        let channels = number("Channels");

        if universe != WORKSPACE_UNIVERSE_INDEX {
            panic!(
                "fixture {id} {name:?} is patched to workspace universe index {universe}. \
                 The daemon sends exactly one universe (index {WORKSPACE_UNIVERSE_INDEX}); \
                 teaching the daemon about universes is a deliberate change, not something to \
                 fold in silently."
            );
        }
        if channels == 0 {
            // Nothing downstream expects an empty fixture: the daemon's slot span is derived
            // from the channels a fixture occupies, and one occupying none is a patch entry
            // for a fixture that cannot be driven. The mode-vs-count check further down
            // cannot catch it either, because zero equals zero.
            panic!(
                "fixture {id} {name:?} is patched with zero channels. Re-pick its mode in \
                 QLC+'s Fixture Manager."
            );
        }
        // In 64 bits, so a hand-edited address near u32::MAX is past the end rather than an
        // overflow, which would panic without saying why in a debug build and wrap past this
        // check in a release one.
        let end = u64::from(address) + u64::from(channels);
        if end > u64::from(UNIVERSE_SLOTS) {
            panic!(
                "fixture {id} {name:?} spans wire slots {}..{end}, past the end of the universe",
                u64::from(address) + 1,
            );
        }
        let ident = ident_of(&name);
        if !ident.starts_with(|c: char| c.is_ascii_alphabetic()) {
            panic!(
                "fixture {id} {name:?} does not yield a usable Rust name (got {ident:?}). \
                 Fixture names become the constants the daemon drives them by, so rename it \
                 in QLC+ to something starting with a letter."
            );
        }
        if let Some(clash) = patch.values().find(|p| ident_of(&p.name) == ident) {
            panic!(
                "fixtures {:?} and {name:?} both map to the constant {ident} — the daemon \
                 could not tell them apart. Rename one in QLC+.",
                clash.name
            );
        }
        let inserted = patch.insert(
            id,
            Patched {
                type_name: String::new(), // assign_type_names fills this in
                name,
                manufacturer: field("Manufacturer"),
                model: field("Model"),
                mode: field("Mode"),
                address,
                channels,
                definition: PathBuf::new(),
                resolved: Vec::new(),
                fields: Vec::new(),
            },
        );
        if inserted.is_some() {
            panic!("duplicate fixture ID {id} in the workspace patch");
        }
    }

    if patch.is_empty() {
        panic!(
            "the workspace has no <Fixture> elements. The patch is authoritative, so an \
             empty one is never right."
        );
    }

    // Overlapping fixtures are the one patch error the generated names cannot catch. Every
    // constant is well-formed on its own, so the build stays clean and only the wire is
    // wrong — two fixtures answering to the same slots, which reads as a broken fixture
    // rather than a broken patch. It takes the whole patch to see, so it cannot live in the
    // per-fixture loop above: the neighbour has not been parsed yet.
    let mut spans: Vec<&Patched> = patch.values().collect();
    spans.sort_by_key(|fixture| fixture.address);
    for pair in spans.windows(2) {
        let (first, second) = (pair[0], pair[1]);
        let first_end = first.address + first.channels;
        if first_end > second.address {
            panic!(
                "fixtures {:?} and {:?} overlap: {:?} spans wire slots {}..{} in {} mode, and \
                 {:?} starts at {}. Re-address one of them in QLC+.",
                first.name,
                second.name,
                first.name,
                first.address + 1,
                first_end,
                first.mode,
                second.name,
                second.address + 1
            );
        }
    }

    patch
}

/// The expression reaching each of a mode's channels, in mode order, through `receiver`.
///
/// The generated file's one view of a fixture's addressing is the instance constant; every
/// other listing of its channels is written as a path into that constant rather than as the
/// slot again, so there is nothing for a second copy to disagree with.
fn channel_paths(fixture: &Patched, receiver: &str) -> Vec<String> {
    let mut paths = vec![String::new(); fixture.resolved.len()];
    for field in &fixture.fields {
        match field {
            Field::Single { index, name } => paths[*index] = format!("{receiver}.{name}"),
            Field::Pair { coarse, fine, name } => {
                paths[*coarse] = format!("{receiver}.{name}.coarse");
                paths[*fine] = format!("{receiver}.{name}.fine");
            }
        }
    }
    paths
}

/// The constant holding each channel's capability table, indexed in mode order. `None` where
/// the definition declares no bands for that channel.
///
/// Named after the struct field rather than the channel, because field names are already
/// checked unique within a type while two channel names punctuating down to one identifier
/// would quietly generate two constants with the same name.
fn capability_tables(shape: &Patched) -> Vec<Option<String>> {
    let mut labels = vec![String::new(); shape.resolved.len()];
    for field in &shape.fields {
        match field {
            Field::Single { index, name } => labels[*index] = name.clone(),
            Field::Pair { coarse, fine, name } => {
                labels[*coarse] = name.clone();
                labels[*fine] = format!("{name}_fine");
            }
        }
    }
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let declared = !shape.resolved[index].capabilities.is_empty();
            declared.then(|| format!("CAPS_{}_{}", ident_of(&shape.type_name), ident_of(label)))
        })
        .collect()
}

/// Writes the values a type's channels are worth knowing by name.
///
/// Two kinds, answering two different questions. A **capability** constant names a band the
/// definition spells out, so the show can say which one it means and let the compiler check
/// that the fixture still has it — that is the vocabulary the wheels are selected from. A
/// **speed** constant resolves which end of a speed channel is fast, which the preset states
/// and no two manufacturers agree on; it is derived here rather than looked up at run time
/// because the answer cannot change while the binary runs.
fn write_value_constants(out: &mut String, shape: &Patched) {
    let tables = capability_tables(shape);

    // Every constant this type could carry, gathered before any is written, because whether
    // a name is usable depends on what else claims it. Repeated capability labels are real —
    // a shutter with four "shutter open" gaps between its strobe speeds, a maintenance
    // channel with six dead bands — and so are distinct labels that punctuate down to one
    // identifier. A name landing on more than one band would silently mean a particular one
    // of them, so the whole group goes unnamed and the table stays there to be read. The
    // check spans the type rather than the channel, since that is where the names collide.
    let mut constants: Vec<(usize, String, String, String)> = Vec::new();
    for field in &shape.fields {
        let index = field.head();
        let channel = &shape.resolved[index];
        let prefix = field.name().to_ascii_uppercase();

        // Which end of a speed channel is fast. QLC+ spells the direction into the preset
        // name, which is the only reason this transfers to a fixture nobody has measured.
        if let Some(preset) = channel.preset.as_deref().filter(|p| p.starts_with("Speed")) {
            let ends = if preset.ends_with("FastSlow") {
                Some((0, 255))
            } else if preset.ends_with("SlowFast") {
                Some((255, 0))
            } else {
                None
            };
            if let Some((fastest, slowest)) = ends {
                let doc = format!("{} at its fastest ({preset}).", channel.name);
                let value = format!("u8 = {fastest}");
                constants.push((index, format!("{prefix}_FASTEST"), doc, value));
                let doc = format!("{} at its slowest.", channel.name);
                let value = format!("u8 = {slowest}");
                constants.push((index, format!("{prefix}_SLOWEST"), doc, value));
            }
        }

        let Some(table) = &tables[index] else {
            continue;
        };
        for (position, capability) in channel.capabilities.iter().enumerate() {
            let ident = ident_of(&capability.name);
            if ident.is_empty() {
                continue;
            }
            let doc = format!(
                "{} — {} ({}–{}).",
                channel.name, capability.name, capability.min, capability.max
            );
            let value = format!("Capability = {table}[{position}]");
            constants.push((index, format!("{prefix}_{ident}"), doc, value));
        }
    }

    let mut claims: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, name, ..) in &constants {
        *claims.entry(name).or_default() += 1;
    }

    let mut previous: Option<usize> = None;
    for (index, name, doc, value) in &constants {
        if claims[name.as_str()] > 1 {
            continue;
        }
        // A blank line between channels, so the block reads as one group per channel.
        if previous != Some(*index) {
            writeln!(out).unwrap();
            previous = Some(*index);
        }
        writeln!(out, "    /// {doc}").unwrap();
        writeln!(out, "    pub const {name}: {value};").unwrap();
    }
}

/// Whether a fixture has `field` as a single 8-bit channel. The colour and dimmer traits hand
/// out a `Channel`, so a fixture whose dimmer is a 16-bit pair cannot implement them; it is
/// driven through its own field instead.
fn carries_8bit(fixture: &Patched, field: &str) -> bool {
    fixture
        .fields
        .iter()
        .any(|f| matches!(f, Field::Single { name, .. } if name == field))
}

/// Renders the fixture table: one named constant per fixture in the QLC+ patch, a struct per
/// fixture *type* with a named field per channel, and the e-stop's mask over them.
///
/// Naming each fixture is what makes the workspace the source of truth, because it hands
/// every direction of drift to the compiler:
///
///   * Patch a **new** fixture in QLC+ that no code drives → its constant is unused, and the
///     build warns about dead code.
///   * Delete or rename a fixture that code drives → its constant is gone, and every use site
///     stops compiling.
///   * Repatch a fixture into a mode without a channel the code writes → the field is gone,
///     or the capability trait is no longer implemented, and again the use site fails.
///
/// That last one is why channels are typed rather than numbered. `WASH_RED_LEG.red` names the red
/// emitter because the definition says that channel of that mode is `IntensityRed`; there is
/// no offset in the source to get wrong, and a fixture with no red simply has no `red`.
fn render_patch(sacn: &Sacn, patch: &BTreeMap<u32, Patched>) -> String {
    let mut out = String::new();

    let mut fixtures: Vec<&Patched> = patch.values().collect();
    fixtures.sort_by_key(|fixture| fixture.address);

    // Import exactly the capability traits this patch implements. Naming them all in the
    // hand-written half would warn about the ones no patched fixture happens to have, and
    // that warning would be noise rather than the signal an unused import usually is.
    let implements = |field: &str| fixtures.iter().any(|fixture| carries_8bit(fixture, field));
    let mut imports = vec!["Channel", "PatchEntry", "Sacn"];
    if implements("red") && implements("green") && implements("blue") {
        imports.push("Rgb");
    }
    if implements("white") {
        imports.push("White");
    }
    if implements("dimmer") {
        imports.push("Dimmer");
    }
    let pairs = |fixture: &Patched| fixture.fields.iter().any(|f| matches!(f, Field::Pair { .. }));
    if fixtures.iter().any(|fixture| pairs(fixture)) {
        imports.push("Channel16");
    }
    if fixtures
        .iter()
        .any(|fixture| fixture.resolved.iter().any(|c| !c.capabilities.is_empty()))
    {
        imports.push("Capability");
    }
    imports.sort_unstable();
    writeln!(out, "use cortex::qlc_plus::{{{}}};", imports.join(", ")).unwrap();
    writeln!(out).unwrap();

    writeln!(
        out,
        "/// The universe the rig is on, the port it is carried over and where a console \
         reaches it."
    )
    .unwrap();
    let [a, b, c, d] = sacn.address.octets();
    writeln!(out, "pub const SACN: Sacn = Sacn {{").unwrap();
    writeln!(out, "    universe: {},", sacn.universe).unwrap();
    writeln!(out, "    port: {},", sacn.port).unwrap();
    writeln!(out, "    address: core::net::Ipv4Addr::new({a}, {b}, {c}, {d}),").unwrap();
    writeln!(out, "}};").unwrap();
    writeln!(out).unwrap();

    // One struct per fixture *type*, shared by every instance of it: three Yaras patched
    // the same way are three constants of one `Yara`, not three identical types. Grouped by
    // the type name `assign_type_names` worked out, keyed on model and mode.
    let mut types: BTreeMap<&str, Vec<&&Patched>> = BTreeMap::new();
    for fixture in &fixtures {
        types.entry(&fixture.type_name).or_default().push(fixture);
    }

    for (type_name, instances) in &types {
        // Every instance of a type came from the same model and mode, so they share a
        // channel layout; the first one describes the shape for all of them.
        let shape = instances[0];
        writeln!(
            out,
            "/// {} {}, {} — {} channel{}.",
            shape.manufacturer,
            shape.model,
            shape.mode,
            shape.channels,
            if shape.channels == 1 { "" } else { "s" },
        )
        .unwrap();
        writeln!(out, "pub struct {type_name} {{").unwrap();
        for field in &shape.fields {
            match field {
                Field::Single { index, name } => {
                    writeln!(out, "    /// {}.", shape.resolved[*index].name).unwrap();
                    writeln!(out, "    pub {name}: Channel,").unwrap();
                }
                Field::Pair { coarse, fine, name } => {
                    writeln!(
                        out,
                        "    /// {} and {}, as one 16-bit value.",
                        shape.resolved[*coarse].name, shape.resolved[*fine].name,
                    )
                    .unwrap();
                    writeln!(out, "    pub {name}: Channel16,").unwrap();
                }
            }
        }
        writeln!(out, "}}").unwrap();
        writeln!(out).unwrap();

        // Positional access is a convenience for fixtures whose channels have no role to
        // name — a motor's mode and frequency channels, say. Which types want it is a property
        // of the hand-written code, not of the patch, so generating it everywhere and
        // letting it go unused is honest; the dead-code warning that matters is the one on
        // the fixture constant.
        writeln!(out, "#[allow(dead_code)]").unwrap();
        writeln!(out, "impl {type_name} {{").unwrap();
        writeln!(out, "    /// Channels the patched mode occupies.").unwrap();
        writeln!(out, "    pub const CHANNELS: usize = {};", shape.channels).unwrap();
        writeln!(out).unwrap();
        writeln!(out, "    /// Every channel, in mode order.").unwrap();
        writeln!(out, "    pub fn all(&self) -> [Channel; Self::CHANNELS] {{").unwrap();
        writeln!(out, "        [{}]", channel_paths(shape, "self").join(", ")).unwrap();
        writeln!(out, "    }}").unwrap();
        write_value_constants(&mut out, shape);
        writeln!(out, "}}").unwrap();
        writeln!(out).unwrap();

        // Capability traits, implemented only where the mode actually carries the channels.
        // This is the type-safety the whole exercise is for: a fixture patched into a mode
        // without colour cannot be handed to code that mixes colour. One impl per type, so
        // it covers every instance.
        let has = |field: &str| carries_8bit(shape, field);
        if has("red") && has("green") && has("blue") {
            writeln!(out, "impl Rgb for {type_name} {{").unwrap();
            for colour in ["red", "green", "blue"] {
                writeln!(out, "    fn {colour}(&self) -> Channel {{ self.{colour} }}").unwrap();
            }
            writeln!(out, "}}").unwrap();
        }
        if has("white") {
            writeln!(out, "impl White for {type_name} {{").unwrap();
            writeln!(out, "    fn white(&self) -> Channel {{ self.white }}").unwrap();
            writeln!(out, "}}").unwrap();
        }
        if has("dimmer") {
            writeln!(out, "impl Dimmer for {type_name} {{").unwrap();
            writeln!(out, "    fn dimmer(&self) -> Channel {{ self.dimmer }}").unwrap();
            writeln!(out, "}}").unwrap();
        }
        writeln!(out).unwrap();
    }

    // The bands each channel of each *type* declares, hoisted out of the instances: four
    // heads of one model say the same thing about their colour wheel, and one table they all
    // point at is both smaller and impossible to have four opinions about.
    for instances in types.values() {
        let shape = instances[0];
        for (index, table) in capability_tables(shape).iter().enumerate() {
            let Some(table) = table else { continue };
            let channel = &shape.resolved[index];
            writeln!(
                out,
                "/// {} {} — the bands its definition declares.",
                shape.model, channel.name,
            )
            .unwrap();
            writeln!(
                out,
                "const {table}: [Capability; {}] = [",
                channel.capabilities.len(),
            )
            .unwrap();
            for capability in &channel.capabilities {
                writeln!(
                    out,
                    "    Capability {{ min: {}, max: {}, preset: {}, name: {:?} }},",
                    capability.min,
                    capability.max,
                    match &capability.preset {
                        Some(preset) => format!("Some({preset:?})"),
                        None => "None".to_string(),
                    },
                    capability.name,
                )
                .unwrap();
            }
            writeln!(out, "];").unwrap();
            writeln!(out).unwrap();
        }
    }

    // The instances: one constant per fixture in the workspace, each an instance of its
    // type with its own start address folded into every channel.
    for fixture in &fixtures {
        writeln!(
            out,
            "/// {} — DMX address {} (slots {}–{}).",
            fixture.name,
            fixture.address + 1,
            fixture.address + 1,
            fixture.address + fixture.channels,
        )
        .unwrap();
        writeln!(
            out,
            "pub const {}: {} = {} {{",
            ident_of(&fixture.name),
            fixture.type_name,
            fixture.type_name,
        )
        .unwrap();
        let channel = |index: usize| format!("Channel::at({})", fixture.resolved[index].slot);
        for field in &fixture.fields {
            match field {
                Field::Single { index, name } => {
                    writeln!(out, "    {name}: {},", channel(*index)).unwrap();
                }
                Field::Pair { coarse, fine, name } => {
                    writeln!(
                        out,
                        "    {name}: Channel16::pair({}, {}),",
                        channel(*coarse),
                        channel(*fine),
                    )
                    .unwrap();
                }
            }
        }
        writeln!(out, "}};").unwrap();
        writeln!(out).unwrap();
    }

    // The same patch as plain data, so the daemon can log what it was built against
    // without a hand-maintained list of fixture names going stale beside it.
    // A static rather than a const: the rig hands this table to the frame loop as a
    // `&'static [PatchEntry]`, and a static has that lifetime outright instead of leaning on
    // a promotion rule.
    writeln!(out, "/// Every patched fixture, in address order.").unwrap();
    writeln!(
        out,
        "pub static PATCH: [PatchEntry; {}] = [",
        fixtures.len()
    )
    .unwrap();
    for fixture in &fixtures {
        writeln!(out, "    PatchEntry {{").unwrap();
        writeln!(out, "        name: {:?},", fixture.name).unwrap();
        writeln!(
            out,
            "        profile: {:?},",
            format!("{} {}, {}", fixture.manufacturer, fixture.model, fixture.mode)
        )
        .unwrap();
        writeln!(out, "        address: {},", fixture.address + 1).unwrap();
        // Read the channels back off the instance rather than restating the slots. The
        // constant above is the one place a fixture's addressing exists; a second literal
        // here would be a copy able to disagree with it.
        writeln!(
            out,
            "        channels: &[{}],",
            channel_paths(fixture, &ident_of(&fixture.name)).join(", ")
        )
        .unwrap();
        writeln!(out, "    }},").unwrap();
    }
    writeln!(out, "];").unwrap();
    writeln!(out).unwrap();

    render_stop(&mut out, &fixtures);

    out
}


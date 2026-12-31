//! The thumb: the children's gamepad, on its own thread, reading the pad's receiver as HID,
//! opened exclusively so that macOS's own game-controller handling, the Games app on Home
//! among it, sees nothing of it.
//!
//! Any of three pads is read. The wired one is `USB Gamepad`. The Suza's receiver is `Android
//! Gamepad`. The ShanWan's comes up as `PC/PS3/Android`, with the Suza's ids, and holding Home
//! six seconds turns it into an Xbox 360 pad, and back. Each identity is read with its own
//! report layout.
//!
//! It logs each button's press and release, read from its pressure where it has one; the two
//! sticks, raw and centred, whenever one moves; and every other axis as it moves between low,
//! middle and high. Each goes by the name the pad's QLC+ input profile gives it; a control the profile does not name, and any bit of the report that is no control's, is
//! logged as unknown.
//!
//! What the show needs of it is handed over as a [`Pad`]: whether the children are using the
//! pad, what is held, which way the sticks point, and how often each trigger, X and Y were
//! pressed.
//!
//! A lost or failed receiver is logged and the thread goes back to waiting for it: losing the
//! pad costs the children their controls, never the program.

use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::convert::Infallible;
use std::error::Error;
use std::ffi::CStr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// How often the receiver is looked for while it is not there.
const DEVICE_POLL: Duration = Duration::from_millis(500);
/// How long to wait after a failure before looking for the receiver again.
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// How long one read waits for a report. Nothing in that time is not a fault: the pad going
/// inactive is looked at, and the read tried again.
const READ_TIMEOUT_MS: i32 = 100;
/// The pad is inactive once no press or change has come in for this long, with nothing held
/// that the show uses.
const INACTIVE_AFTER: Duration = Duration::from_secs(10);
/// A centred stick axis points that way from this far out; nearer the middle, it does not.
const STICK_POINTS_FROM: f32 = 0.5;

/// What the children are doing with the pad, for the show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// Whether the children are using it: from a press or a change, until none has come in for
    /// a while with nothing held.
    pub active: bool,
    /// Whether B is held.
    pub b: bool,
    /// Whether either stick is clicked in and held.
    pub click: bool,
    /// Whether A is held.
    pub a: bool,
    /// Which way the left stick points, each -1, 0 or +1: right, and up, are +1.
    pub x: i8,
    pub y: i8,
    /// Which way the 4-way stick is pressed, the same way; opposite directions at once cancel.
    pub four_way_x: i8,
    pub four_way_y: i8,
    /// How often each trigger has been pressed since the program started: counters, not flags,
    /// so a press between two looks is not missed.
    pub left_trigger_1: u64,
    pub left_trigger_2: u64,
    pub right_trigger_1: u64,
    pub right_trigger_2: u64,
    /// How often the X and Y buttons have been pressed, the same way.
    pub x_button: u64,
    pub y_button: u64,
}

impl Pad {
    /// The pad with nothing in use, keeping the counts.
    fn idle(self) -> Self {
        Self {
            left_trigger_1: self.left_trigger_1,
            left_trigger_2: self.left_trigger_2,
            right_trigger_1: self.right_trigger_1,
            right_trigger_2: self.right_trigger_2,
            x_button: self.x_button,
            y_button: self.y_button,
            ..Self::default()
        }
    }
}

/// The pad as last read. Cheap to clone; reading it never waits on the pad for longer than a
/// copy. With no receiver, it is inactive.
#[derive(Clone)]
pub struct Thumb(Arc<Mutex<Pad>>);

impl Thumb {
    pub fn pad(&self) -> Pad {
        // A poisoned lock means a thread panicked holding it, which under `panic = "abort"`
        // cannot happen; if it ever does, that is a bug to see.
        *self.0.lock().expect("thumb: poisoned")
    }

    fn publish(&self, pad: Pad) {
        *self.0.lock().expect("thumb: poisoned") = pad;
    }
}

type Failure = Box<dyn Error + Send + Sync>;

// The channels' names, generated from the pad's QLC+ input profile by build.rs.
mod profile {
    include!(concat!(env!("OUT_DIR"), "/profile.rs"));
}

/// One identity of the receiver: its input report, and the profile that names its controls.
struct Identity {
    name: &'static str,
    /// What the log calls it, short.
    mode: &'static str,
    vid: u16,
    pid: u16,
    /// Its product string, where another identity has the same ids.
    product: Option<&'static str>,
    /// The usage page and usage of the interface to read, where the receiver has others.
    usage: Option<(u16, u16)>,
    report_len: usize,
    controls: &'static [Control],
    /// Bits that are read from elsewhere because they cannot be trusted, as (byte, bit).
    ignored: &'static [(usize, u8)],
    /// The 4-way stick's pressure bytes, and the stick axes it moves as well: while it is
    /// touched, a change in those axes is the 4-way stick's, not the stick's they belong to.
    four_way: &'static [usize],
    four_way_axes: &'static [At],
    /// The byte of the hat switch the 4-way stick is read from. Where there is none, it is read
    /// from the controls named `4-way stick right` and so on.
    four_way_hat: Option<usize>,
    /// Which way the left stick's Y reads when it is pushed up, -1 or +1.
    up: i8,
    /// The two sticks' axes, logged raw and centred together whenever one changes, not by
    /// level.
    sticks: &'static [Stick],
    /// Channel numbers, names, and whether each is a button.
    profile: &'static [(usize, &'static str, bool)],
}

/// One control, as the report descriptor declares it.
struct Control {
    /// The descriptor's usage, which names the control where the profile does not.
    usage: &'static str,
    /// Its channel in the identity's profile, if it has one.
    channel: Option<usize>,
    at: At,
}

/// Where a control sits in the report.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// One bit: a button.
    Bit { byte: usize, bit: u8 },
    /// A byte of how hard a button is pressed, from 0 to 255: a button.
    Pressure(usize),
    /// An unsigned byte: a stick resting in the middle, or an analog trigger resting low.
    U8(usize),
    /// A signed little-endian 16-bit value: a stick, resting in the middle.
    I16(usize),
    /// An unsigned little-endian 16-bit value from 0 to 1023.
    U10(usize),
    /// A hat switch in the low half of a byte: 0 to 7 clockwise from up, anything else centred.
    Hat(usize),
    /// A report header: a message type byte, which must be 0, and then a byte of the report's
    /// length, which must be its length. No control.
    Header(usize),
    /// A report ID byte, which must be the one the descriptor declares. No control.
    ReportId { byte: usize, id: u8 },
}

const fn button(usage: &'static str, channel: Option<usize>, byte: usize, bit: u8) -> Control {
    Control { usage, channel, at: At::Bit { byte, bit } }
}

const fn axis(usage: &'static str, channel: Option<usize>, at: At) -> Control {
    Control { usage, channel, at }
}

/// One stick axis, and where it was measured to be at full travel either way and at rest. An
/// axis does not rest on one value: it wobbles, and on this pad right stick X rests somewhere
/// else in each LED state and each session. So it rests in a band, which reads 0, and each side
/// of the band is scaled to its own end: an axis whose rest is off centre still reads -1 at one
/// end and +1 at the other.
struct Stick {
    at: At,
    low: i32,
    rest_from: i32,
    rest_to: i32,
    high: i32,
}

const fn stick(at: At, low: i32, rest_from: i32, rest_to: i32, high: i32) -> Stick {
    assert!(low < rest_from && rest_from <= rest_to && rest_to < high, "a stick's band is out of order");
    Stick { at, low, rest_from, rest_to, high }
}

/// How far beyond its resting band a centred stick still reads as at rest, so its wobble there
/// neither moves anything nor fills the log.
const STICK_DEAD_ZONE: f32 = 0.05;

impl Stick {
    /// The value centred and scaled, from -1 to +1, and 0 in the resting band and dead zone.
    fn centred(&self, value: i32) -> f32 {
        let centred = if value < self.rest_from {
            (value - self.rest_from) as f32 / (self.rest_from - self.low) as f32
        } else if value > self.rest_to {
            (value - self.rest_to) as f32 / (self.high - self.rest_to) as f32
        } else {
            0.0
        };
        let centred = centred.clamp(-1.0, 1.0);
        if centred.abs() < STICK_DEAD_ZONE { 0.0 } else { centred }
    }
}

const fn pressure(usage: &'static str, channel: Option<usize>, byte: usize) -> Control {
    Control { usage, channel, at: At::Pressure(byte) }
}

/// A pressure byte reads pressed from this value up, and released again below the lower one,
/// so a half press does not flicker between the two.
const PRESSED_FROM: u8 = 64;
const RELEASED_BELOW: u8 = 32;

/// How long after the 4-way stick is let go the axes it moves are still taken to be its: its
/// pressure can reach zero a report or two before the axes return.
const FOUR_WAY_SETTLE: Duration = Duration::from_millis(100);

/// Plain HID, report ID 1, 8 bytes with the ID in byte 0: the sticks' Rz, Z, X and Y in bytes
/// 1 to 4; the hat switch in the low half of byte 5; 12 buttons from bit 4 of byte 5; then 8
/// vendor bits in byte 7, no control's, so logged as unknown. QLC+ numbers a HID device's axes
/// first and its buttons after, each in report order, and does not see the hat switch.
const WIRED_PS3: &[Control] = &[
    axis("report ID", None, At::ReportId { byte: 0, id: 0x01 }),
    axis("hat switch", None, At::Hat(5)),
    axis("Rz", Some(0), At::U8(1)),
    axis("Z", Some(1), At::U8(2)),
    axis("X", Some(2), At::U8(3)),
    axis("Y", Some(3), At::U8(4)),
    button("button 1", Some(4), 5, 4),
    button("button 2", Some(5), 5, 5),
    button("button 3", Some(6), 5, 6),
    button("button 4", Some(7), 5, 7),
    button("button 5", Some(8), 6, 0),
    button("button 6", Some(9), 6, 1),
    button("button 7", Some(10), 6, 2),
    button("button 8", Some(11), 6, 3),
    button("button 9", Some(12), 6, 4),
    button("button 10", Some(13), 6, 5),
    button("button 11", Some(14), 6, 6),
    button("button 12", Some(15), 6, 7),
];

/// Plain HID, no report ID, 9 bytes: 15 buttons from bit 0 of byte 0; the hat switch in the
/// low half of byte 2; the sticks' X, Y, Z and Rz in bytes 3 to 6; the lower triggers' travel,
/// as brake and accelerator, in bytes 7 and 8. Buttons 3 and 6 are declared, but the pad has
/// no such buttons. QLC+ numbers a HID device's axes first and its buttons after, each in
/// report order, and does not see the hat switch.
const SUZA: &[Control] = &[
    axis("hat switch", None, At::Hat(2)),
    axis("X", Some(0), At::U8(3)),
    axis("Y", Some(1), At::U8(4)),
    axis("Z", Some(2), At::U8(5)),
    axis("Rz", Some(3), At::U8(6)),
    axis("brake", Some(4), At::U8(7)),
    axis("accelerator", Some(5), At::U8(8)),
    button("button 1", Some(6), 0, 0),
    button("button 2", Some(7), 0, 1),
    button("button 3", None, 0, 2),
    button("button 4", Some(9), 0, 3),
    button("button 5", Some(10), 0, 4),
    button("button 6", None, 0, 5),
    button("button 7", Some(12), 0, 6),
    button("button 8", Some(13), 0, 7),
    button("button 9", Some(14), 1, 0),
    button("button 10", Some(15), 1, 1),
    button("button 11", Some(16), 1, 2),
    button("button 12", Some(17), 1, 3),
    button("button 13", Some(18), 1, 4),
    button("button 14", Some(19), 1, 5),
    button("button 15", Some(20), 1, 6),
];

/// Plain HID, no report ID, 27 bytes: 13 buttons from bit 0 of byte 0; the hat switch in the
/// low half of byte 2; the sticks' X, Y, Z and Rz in bytes 3 to 6; then 12 vendor bytes and
/// four vendor 16-bit values from 0 to 1023. QLC+ numbers a HID device's axes first and its
/// buttons after, each in report order, and sees neither the hat switch nor the vendor values.
///
/// Vendor bytes 0x24 to 0x2b are the pressure of buttons 1 to 8, and 0x20 to 0x23 that of the
/// 4-way stick's right, left, up and down. Button bits chatter on this pad, B's from a touch on
/// Home, while the pressure bytes stay clean, so a button with a pressure byte is read from it
/// and its bit is ignored. Buttons 9 to 13 have none, and are read from their bits. In the
/// LED 1 state the 4-way stick also moves X and Y.
const PC_PS3_ANDROID: &[Control] = &[
    axis("hat switch", None, At::Hat(2)),
    pressure("4-way stick right", None, 7),
    pressure("4-way stick left", None, 8),
    pressure("4-way stick up", None, 9),
    pressure("4-way stick down", None, 10),
    axis("vendor 0x2c", None, At::U10(19)),
    axis("vendor 0x2d", None, At::U10(21)),
    axis("vendor 0x2e", None, At::U10(23)),
    axis("vendor 0x2f", None, At::U10(25)),
    axis("X", Some(0), At::U8(3)),
    axis("Y", Some(1), At::U8(4)),
    axis("Z", Some(2), At::U8(5)),
    axis("Rz", Some(3), At::U8(6)),
    pressure("button 1", Some(4), 11),
    pressure("button 2", Some(5), 12),
    pressure("button 3", Some(6), 13),
    pressure("button 4", Some(7), 14),
    pressure("button 5", Some(8), 15),
    pressure("button 6", Some(9), 16),
    pressure("button 7", Some(10), 17),
    pressure("button 8", Some(11), 18),
    button("button 9", Some(12), 1, 0),
    button("button 10", Some(13), 1, 1),
    button("button 11", Some(14), 1, 2),
    button("button 12", Some(15), 1, 3),
    button("button 13", Some(16), 1, 4),
];

/// As Apple's Xbox driver presents it, no report ID, 20 bytes: a two-byte header; buttons 12
/// to 15, 9, 10, 7 and 8 in byte 2; buttons 5, 6 and 11, a gap, and buttons 1 to 4 in byte 3;
/// the analog triggers Z and Rz in bytes 4 and 5; the sticks' X, Y, Rx and Ry as 16-bit values
/// from byte 6; then six bytes of padding. Its profile numbers the axes first and the buttons
/// after, each in report order, as QLC+ does for the other identity.
const XBOX_360: &[Control] = &[
    axis("report header", None, At::Header(0)),
    axis("Z", Some(0), At::U8(4)),
    axis("Rz", Some(1), At::U8(5)),
    axis("X", Some(2), At::I16(6)),
    axis("Y", Some(3), At::I16(8)),
    axis("Rx", Some(4), At::I16(10)),
    axis("Ry", Some(5), At::I16(12)),
    button("button 12", Some(6), 2, 0),
    button("button 13", Some(7), 2, 1),
    button("button 14", Some(8), 2, 2),
    button("button 15", Some(9), 2, 3),
    button("button 9", Some(10), 2, 4),
    button("button 10", Some(11), 2, 5),
    button("button 7", Some(12), 2, 6),
    button("button 8", Some(13), 2, 7),
    button("button 5", Some(14), 3, 0),
    button("button 6", Some(15), 3, 1),
    button("button 11", Some(16), 3, 2),
    button("button 1", Some(17), 3, 4),
    button("button 2", Some(18), 3, 5),
    button("button 3", Some(19), 3, 6),
    button("button 4", Some(20), 3, 7),
];

const _: () = check(WIRED_PS3, profile::WIRED_PS3);
const _: () = check(SUZA, profile::SUZA);
const _: () = check(PC_PS3_ANDROID, profile::PC_PS3_ANDROID);
const _: () = check(XBOX_360, profile::XBOX_360);

/// Fails the build where the profile has a channel that is no control's, or calls a button a
/// slider or a slider a button.
const fn check(controls: &[Control], profile: &[(usize, &str, bool)]) {
    let mut p = 0;
    while p < profile.len() {
        let (channel, _, button) = profile[p];
        let mut found = false;
        let mut c = 0;
        while c < controls.len() {
            if let Some(number) = controls[c].channel
                && number == channel
            {
                let is_button = matches!(controls[c].at, At::Bit { .. } | At::Pressure(_));
                assert!(is_button == button, "the profile calls a button a slider, or a slider a button");
                found = true;
            }
            c += 1;
        }
        assert!(found, "the profile has a channel that is no control's");
        p += 1;
    }
}

/// Looked for in this order: the wired pad first, so it is the one read when another is there
/// too; then the Suza's, as the ShanWan's first identity has its ids under any product string.
const IDENTITIES: [Identity; 4] = [
    Identity {
        // The product string is padded with spaces, so the ids alone pick it out.
        name: "USB Gamepad",
        mode: "Wired",
        vid: 0x0810,
        pid: 0x0001,
        product: None,
        usage: None,
        report_len: 8,
        controls: WIRED_PS3,
        ignored: &[],
        four_way: &[],
        four_way_axes: &[],
        four_way_hat: Some(5),
        // As HID has it; not measured on this pad.
        up: -1,
        // Not measured: every axis taken to rest at 127 or 128 and reach 0 and 255.
        sticks: &[
            stick(At::U8(3), 0, 127, 128, 255),
            stick(At::U8(4), 0, 127, 128, 255),
            stick(At::U8(2), 0, 127, 128, 255),
            stick(At::U8(1), 0, 127, 128, 255),
        ],
        profile: profile::WIRED_PS3,
    },
    Identity {
        name: "Android Gamepad",
        mode: "Suza",
        vid: 0x2563,
        pid: 0x0575,
        product: Some("Android Gamepad"),
        // The game pad: the receiver's other interface is a keyboard, a mouse and media keys.
        usage: Some((0x01, 0x05)),
        report_len: 9,
        controls: SUZA,
        ignored: &[],
        four_way: &[],
        four_way_axes: &[],
        four_way_hat: Some(2),
        // As HID has it; not measured on this pad.
        up: -1,
        // As measured: every axis rests at 128 and reaches 0 and 255.
        sticks: &[
            stick(At::U8(3), 0, 128, 128, 255),
            stick(At::U8(4), 0, 128, 128, 255),
            stick(At::U8(5), 0, 128, 128, 255),
            stick(At::U8(6), 0, 128, 128, 255),
        ],
        profile: profile::SUZA,
    },
    Identity {
        name: "PC/PS3/Android",
        mode: "PS3",
        vid: 0x2563,
        pid: 0x0575,
        product: None,
        usage: None,
        report_len: 27,
        controls: PC_PS3_ANDROID,
        // Buttons 1 to 8, read from their pressure bytes.
        ignored: &[(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (0, 5), (0, 6), (0, 7)],
        four_way: &[7, 8, 9, 10],
        four_way_axes: &[At::U8(3), At::U8(4)],
        four_way_hat: None,
        // As measured: the 4-way stick's up reads 0.
        up: -1,
        // As measured: the sticks rest at 128 with binary sticks and at 127 with analog ones.
        // Right stick X rests at 128 with binary sticks, where it does not respond, and between
        // 172 and 182 with analog ones, where it was never seen below 129: its left is lost.
        sticks: &[
            stick(At::U8(3), 0, 127, 128, 255),
            stick(At::U8(4), 0, 127, 128, 255),
            stick(At::U8(5), 0, 128, 184, 255),
            stick(At::U8(6), 0, 127, 128, 255),
        ],
        profile: profile::PC_PS3_ANDROID,
    },
    Identity {
        name: "XBOX 360 For Windows",
        mode: "Xbox",
        vid: 0x045e,
        pid: 0x028e,
        product: None,
        usage: None,
        report_len: 20,
        controls: XBOX_360,
        ignored: &[],
        four_way: &[],
        four_way_axes: &[],
        four_way_hat: None,
        // As an Xbox 360 pad reports it; not measured on this one.
        up: 1,
        // As measured: left X rests at 0, the Ys at -256. Right stick X never goes below 0, and
        // rested between 12032 and 16128 over the sessions measured.
        sticks: &[
            stick(At::I16(6), -32768, 0, 0, 32767),
            stick(At::I16(8), -32768, -256, -256, 32767),
            stick(At::I16(10), 0, 12000, 16200, 32767),
            stick(At::I16(12), -32768, -256, -256, 32767),
        ],
        profile: profile::XBOX_360,
    },
];

/// Where an axis is: an axis is logged as it moves from one to another, not on every value.
#[derive(Clone, Copy, PartialEq)]
enum Level {
    Low,
    Middle,
    High,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Low => "low",
            Level::Middle => "middle",
            Level::High => "high",
        }
    }
}

/// Starts the thumb on its own thread, and returns what it reads.
pub fn spawn() -> Thumb {
    let thumb = Thumb(Arc::new(Mutex::new(Pad::default())));
    let publisher = thumb.clone();
    thread::Builder::new()
        .name("thumb".into())
        .spawn(move || run(&publisher))
        .expect("cannot start the thumb thread");
    thumb
}

fn run(thumb: &Thumb) -> ! {
    // A HID layer that will not start cannot be waited out.
    let mut api = HidApi::new().expect("thumb: cannot start the HID layer");
    api.set_open_exclusive(true);
    loop {
        let (identity, device) = wait_for_pad(&mut api);
        let Err(e) = follow(identity, &device, thumb);
        drop(device);
        let pad = thumb.pad();
        if pad.active {
            eprintln!("thumb: {}: inactive", identity.mode);
        }
        thumb.publish(pad.idle());
        eprintln!("thumb: {}: {e}; looking for it again in {}s", identity.mode, RETRY_AFTER.as_secs());
        thread::sleep(RETRY_AFTER);
    }
}

/// Whether the pad is in use: since the last press or change, or while something is held.
struct Activity {
    last: Option<Instant>,
    active: bool,
}

impl Activity {
    /// Takes in whether anything was pressed, changed or held just now, and logs a change of
    /// state.
    fn update(&mut self, mode: &str, now: Instant, busy: bool) -> bool {
        if busy {
            self.last = Some(now);
        }
        let active = self.last.is_some_and(|last| now.duration_since(last) < INACTIVE_AFTER);
        if active != self.active {
            eprintln!("thumb: {mode}: {}", if active { "active" } else { "inactive" });
            self.active = active;
        }
        active
    }
}

/// The index of the control the profile gives `name`. The show needs it, so a profile without
/// it is a fault that waiting cannot fix.
fn named(names: &[String], identity: &Identity, name: &str) -> usize {
    names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("thumb: {}'s profile has no control named {name:?}", identity.name))
}

/// The index of the 4-way stick's control for `direction`. Under the first identity its
/// directions are no profile's channels, so their names are marked unknown.
fn four_way(names: &[String], identity: &Identity, direction: &str) -> usize {
    let name = format!("4-way stick {direction}");
    names
        .iter()
        .position(|n| *n == name || n.strip_prefix("unknown ") == Some(name.as_str()))
        .unwrap_or_else(|| panic!("thumb: {} has no control named {name:?}", identity.name))
}

/// Whether the button `c` is held: from its pressure, or its bit.
fn held(identity: &Identity, pressed: &[bool], report: &[u8], c: usize) -> bool {
    match identity.controls[c].at {
        At::Pressure(_) => pressed[c],
        At::Bit { byte, bit } => report[byte] >> bit & 1 != 0,
        _ => panic!("thumb: {}'s control {c} is no button", identity.name),
    }
}

/// Which way a centred axis points: -1, 0 or +1.
fn direction_of(centred: f32) -> i8 {
    if centred >= STICK_POINTS_FROM {
        1
    } else if centred <= -STICK_POINTS_FROM {
        -1
    } else {
        0
    }
}

/// Reads the pad's reports, logs each change and publishes what the show needs, until a read
/// fails.
fn follow(identity: &Identity, device: &HidDevice, thumb: &Thumb) -> Result<Infallible, Failure> {
    let mode = identity.mode;
    let names: Vec<String> = identity.controls.iter().map(|c| name(identity, c)).collect();
    let b = named(&names, identity, "B");
    let clicks = [named(&names, identity, "Left stick click"), named(&names, identity, "Right stick click")];
    let stick_x = named(&names, identity, "Left stick X");
    let stick_y = named(&names, identity, "Left stick Y");
    let four_way_buttons = identity
        .four_way_hat
        .is_none()
        .then(|| ["right", "left", "up", "down"].map(|d| four_way(&names, identity, d)));
    let triggers = ["Left trigger 1", "Left trigger 2", "Right trigger 1", "Right trigger 2"]
        .map(|name| named(&names, identity, name));
    let (x_button, y_button) = (named(&names, identity, "X"), named(&names, identity, "Y"));
    let a = named(&names, identity, "A");
    let mut activity = Activity { last: None, active: false };
    // The counts go on from where the last receiver left them.
    let mut pad = thumb.pad().idle();
    let known = known_bits(identity);
    let mut buffer = [0u8; 64];
    // Compared against all zeros at first, so whatever the first report holds is logged.
    let mut previous = vec![0u8; identity.report_len];
    // Whether each pressure button is pressed: the thresholds' gap needs it remembered.
    let mut pressed = vec![false; identity.controls.len()];
    // Each stick axis as last logged, centred, in the order of `identity.sticks`; an axis the
    // 4-way stick moves is held there while the 4-way stick has it. From all zeros at first.
    let mut sticks_logged: Vec<f32> =
        identity.sticks.iter().map(|stick| stick.centred(level(stick.at, &previous).1)).collect();
    // Each other axis's level as last logged; `None` for what is not such an axis.
    let mut logged: Vec<Option<Level>> = identity
        .controls
        .iter()
        .map(|c| match c.at {
            At::Bit { .. } | At::Pressure(_) | At::Hat(_) | At::Header(_) | At::ReportId { .. } => None,
            at => Some(level(at, &previous).0),
        })
        .collect();
    let mut four_way_until: Option<Instant> = None;
    // The first report is compared against all zeros, so its differences are no one's doing.
    let mut first = true;
    loop {
        let len = device
            .read_timeout(&mut buffer, READ_TIMEOUT_MS)
            .map_err(|e| format!("reading: {e}"))?;
        if len == 0 {
            // Nothing new, but the pad may have gone inactive in the meantime.
            let held = pad.a
                || pad.b
                || pad.click
                || pad.x != 0
                || pad.y != 0
                || pad.four_way_x != 0
                || pad.four_way_y != 0;
            pad.active = activity.update(mode, Instant::now(), held);
            thumb.publish(pad);
            continue;
        }
        if len != identity.report_len {
            return Err(format!(
                "a report of {len} bytes from {}, which sends {}",
                identity.name, identity.report_len
            )
            .into());
        }
        let report = &buffer[..len];

        let now = Instant::now();
        if identity.four_way.iter().any(|&byte| report[byte] != 0) {
            four_way_until = Some(now + FOUR_WAY_SETTLE);
        }
        let four_way_has_axes = four_way_until.is_some_and(|until| now < until);
        // Whether a button or the hat switch changed in this report, and which controls were
        // pressed in it: a button down, or an analog trigger pushed high.
        let mut pressed_or_released = false;
        let mut pressed_now = vec![false; identity.controls.len()];

        for (i, (control, name)) in identity.controls.iter().zip(&names).enumerate() {
            match control.at {
                At::Pressure(byte) => {
                    let value = report[byte];
                    let is = if pressed[i] { value >= RELEASED_BELOW } else { value >= PRESSED_FROM };
                    if is != pressed[i] {
                        eprintln!("thumb: {mode}: {name} {} ({value})", if is { "pressed" } else { "released" });
                        pressed[i] = is;
                        pressed_now[i] = is;
                        pressed_or_released = true;
                    }
                }
                At::Bit { byte, bit } => {
                    let was = previous[byte] >> bit & 1 != 0;
                    let is = report[byte] >> bit & 1 != 0;
                    if is != was {
                        eprintln!("thumb: {mode}: {name} {}", if is { "pressed" } else { "released" });
                        pressed_now[i] = is;
                        pressed_or_released = true;
                    }
                }
                At::Hat(byte) => {
                    let was = direction(previous[byte]);
                    let is = direction(report[byte]);
                    if is != was {
                        eprintln!("thumb: {mode}: {name} {is}");
                        pressed_or_released = true;
                    }
                }
                At::Header(byte) => {
                    let (kind, length) = (report[byte], usize::from(report[byte + 1]));
                    if kind != 0 || length != len {
                        return Err(format!(
                            "a report with message type {kind:#04x} and length {length}, \
                             not type 0x00 and length {len}"
                        )
                        .into());
                    }
                    if previous[byte..byte + 2] != report[byte..byte + 2] {
                        eprintln!("thumb: {mode}: report header: message type {kind:#04x}, length {length}");
                    }
                }
                At::ReportId { byte, id } => {
                    if report[byte] != id {
                        return Err(format!("a report with ID {:#04x}, not {id:#04x}", report[byte]).into());
                    }
                }
                at => {
                    // The sticks are logged raw and centred, below.
                    if identity.sticks.iter().any(|stick| stick.at == at) {
                        continue;
                    }
                    let (is, value) = level(at, report);
                    if Some(is) != logged[i] {
                        eprintln!("thumb: {mode}: {name} {} ({value})", is.word());
                        if is == Level::High {
                            pressed_now[i] = true;
                            pressed_or_released = true;
                        }
                        logged[i] = Some(is);
                    }
                }
            }
        }

        // Both sticks' axes, raw and centred, on one line, whenever one of them changes as
        // centred to two places, so a wobble inside the resting band logs nothing.
        let mut changed = false;
        let mut values = Vec::new();
        // Which way the left stick points; an axis the 4-way stick has points nowhere.
        let (mut x, mut y) = (0, 0);
        for (s, stick) in identity.sticks.iter().enumerate() {
            let c = identity
                .controls
                .iter()
                .position(|control| control.at == stick.at)
                .expect("thumb: a stick axis that is no control");
            let name = &names[c];
            let raw = level(stick.at, report).1;
            if four_way_has_axes && identity.four_way_axes.contains(&stick.at) {
                values.push(format!("{name} {raw} (the 4-way stick's)"));
                continue;
            }
            let is = stick.centred(raw);
            changed |= (sticks_logged[s] * 100.0).round() != (is * 100.0).round();
            sticks_logged[s] = is;
            values.push(format!("{name} {raw} ({is:+.2})"));
            if c == stick_x {
                x = direction_of(is);
            } else if c == stick_y {
                y = direction_of(is) * identity.up;
            }
        }
        if changed {
            eprintln!("thumb: {mode}: sticks: {}", values.join(", "));
        }

        let a_held = held(identity, &pressed, report, a);
        let b_held = held(identity, &pressed, report, b);
        let click = clicks.iter().any(|&c| held(identity, &pressed, report, c));
        let is = |c| i8::from(held(identity, &pressed, report, c));
        let (four_way_x, four_way_y) = match (identity.four_way_hat, four_way_buttons) {
            (Some(byte), None) => hat_points(report[byte]),
            (None, Some([right, left, up, down])) => (is(right) - is(left), is(up) - is(down)),
            _ => unreachable!("thumb: the 4-way stick is read from both or neither of a hat and buttons"),
        };
        let moved = (x, y) != (pad.x, pad.y);
        let pushed = x != 0 || y != 0 || four_way_x != 0 || four_way_y != 0;
        let busy = (!first && (pressed_or_released || moved)) || a_held || b_held || click || pushed;
        // A press in the first report is something held as the receiver came, not a press.
        let presses = |c: usize| u64::from(!first && pressed_now[c]);
        pad = Pad {
            active: activity.update(mode, now, busy),
            a: a_held,
            b: b_held,
            click,
            x,
            y,
            four_way_x,
            four_way_y,
            left_trigger_1: pad.left_trigger_1 + presses(triggers[0]),
            left_trigger_2: pad.left_trigger_2 + presses(triggers[1]),
            right_trigger_1: pad.right_trigger_1 + presses(triggers[2]),
            right_trigger_2: pad.right_trigger_2 + presses(triggers[3]),
            x_button: pad.x_button + presses(x_button),
            y_button: pad.y_button + presses(y_button),
        };
        thumb.publish(pad);
        first = false;

        for (i, mask) in known.iter().enumerate() {
            let unknown = !mask;
            if (previous[i] ^ report[i]) & unknown != 0 {
                let bits = if *mask == 0 { String::new() } else { format!(", bits {unknown:#04x}") };
                eprintln!(
                    "thumb: {mode}: unknown byte {i}{bits}: {:#04x} → {:#04x}",
                    previous[i] & unknown,
                    report[i] & unknown
                );
            }
        }

        previous.copy_from_slice(report);
    }
}

/// A control's name in the identity's profile, or, where the profile has none, its usage,
/// marked unknown.
fn name(identity: &Identity, control: &Control) -> String {
    let named = control
        .channel
        .and_then(|channel| identity.profile.iter().find(|(number, _, _)| *number == channel));
    match named {
        Some((_, name, _)) => (*name).to_string(),
        None => format!("unknown {}", control.usage),
    }
}

/// Per byte of the report, the bits that belong to a control, or are ignored.
fn known_bits(identity: &Identity) -> Vec<u8> {
    let mut known = vec![0u8; identity.report_len];
    for &(byte, bit) in identity.ignored {
        known[byte] |= 1 << bit;
    }
    for control in identity.controls {
        match control.at {
            At::Bit { byte, bit } => known[byte] |= 1 << bit,
            At::U8(byte) | At::Pressure(byte) => known[byte] = 0xff,
            At::I16(byte) | At::U10(byte) => {
                known[byte] = 0xff;
                known[byte + 1] = 0xff;
            }
            At::Hat(byte) => known[byte] |= 0x0f,
            At::Header(byte) => {
                known[byte] = 0xff;
                known[byte + 1] = 0xff;
            }
            At::ReportId { byte, .. } => known[byte] = 0xff,
        }
    }
    known
}

/// A hat switch's direction, from the low half of its byte.
fn direction(byte: u8) -> &'static str {
    match byte & 0x0f {
        0 => "up",
        1 => "up-right",
        2 => "right",
        3 => "down-right",
        4 => "down",
        5 => "down-left",
        6 => "left",
        7 => "up-left",
        _ => "centred",
    }
}

/// Which way a hat switch points, from the low half of its byte, each -1, 0 or +1: right, and
/// up, are +1.
fn hat_points(byte: u8) -> (i8, i8) {
    match byte & 0x0f {
        0 => (0, 1),
        1 => (1, 1),
        2 => (1, 0),
        3 => (1, -1),
        4 => (0, -1),
        5 => (-1, -1),
        6 => (-1, 0),
        7 => (-1, 1),
        _ => (0, 0),
    }
}

/// Where an axis is, and its value: the outer quarters of its range are low and high.
fn level(at: At, report: &[u8]) -> (Level, i32) {
    let (value, low, high) = match at {
        At::U8(byte) => (i32::from(report[byte]), 64, 192),
        At::I16(byte) => (i32::from(i16::from_le_bytes([report[byte], report[byte + 1]])), -16384, 16384),
        At::U10(byte) => (i32::from(u16::from_le_bytes([report[byte], report[byte + 1]])), 256, 768),
        At::Bit { .. } | At::Pressure(_) | At::Hat(_) | At::Header(_) | At::ReportId { .. } => {
            unreachable!("a button, a hat switch, a header or a report ID has no level")
        }
    };
    let level = if value < low {
        Level::Low
    } else if value >= high {
        Level::High
    } else {
        Level::Middle
    };
    (level, value)
}

/// Whether a HID device is the identity's interface to read.
fn is_identity(identity: &Identity, info: &DeviceInfo) -> bool {
    (info.vendor_id(), info.product_id()) == (identity.vid, identity.pid)
        && identity.product.is_none_or(|product| info.product_string() == Some(product))
        && identity.usage.is_none_or(|usage| (info.usage_page(), info.usage()) == usage)
}

/// Waits for a receiver under any identity and opens it exclusively. A failure to open is
/// logged when it changes, so a standing one says its piece once.
fn wait_for_pad(api: &mut HidApi) -> (&'static Identity, HidDevice) {
    let mut announced = false;
    let mut last_complaint = None;
    loop {
        match api.refresh_devices() {
            Ok(()) => {
                for identity in &IDENTITIES {
                    let Some(info) = api.device_list().find(|info| is_identity(identity, info)) else {
                        continue;
                    };
                    match open(api, identity, info.path()) {
                        Ok(device) => {
                            eprintln!(
                                "thumb: {}: found {} ({:#06x}:{:#06x})",
                                identity.mode, identity.name, identity.vid, identity.pid
                            );
                            return (identity, device);
                        }
                        // The identities after it may match the same receiver more loosely, and
                        // would read it with the wrong layout: it is tried again at the next look.
                        Err(e) => {
                            complain(&mut last_complaint, format!("cannot open it: {e}"));
                            break;
                        }
                    }
                }
            }
            Err(e) => complain(&mut last_complaint, format!("cannot list the HID devices: {e}")),
        }
        if !announced {
            eprintln!("thumb: waiting for its receiver");
            announced = true;
        }
        thread::sleep(DEVICE_POLL);
    }
}

/// Opens one identity, and checks that it is held exclusively: shared, macOS would act on the
/// pad as well.
fn open(api: &HidApi, identity: &Identity, path: &CStr) -> Result<HidDevice, Failure> {
    let device = api.open_path(path).map_err(|e| format!("{}: {e}", identity.name))?;
    match device.is_open_exclusive() {
        Ok(true) => Ok(device),
        Ok(false) => Err(format!("{}: opened, but not exclusively", identity.name).into()),
        Err(e) => Err(format!("{}: cannot tell whether it is exclusive: {e}", identity.name).into()),
    }
}

fn complain(last: &mut Option<String>, complaint: String) {
    if last.as_ref() != Some(&complaint) {
        eprintln!("thumb: {complaint}");
        *last = Some(complaint);
    }
}

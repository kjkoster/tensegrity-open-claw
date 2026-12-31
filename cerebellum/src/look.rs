//! The look. While the pad is idle, the music runs it: movement, colour and gobo are what
//! `music` asks for. While the pad is active, the children run it, from white and open: left
//! trigger 1 and 2 step forwards and back through the colour wheel's colours, and right
//! trigger 1 and 2 through the gobo wheel's gobos, open among them. When the pad goes idle,
//! the heads hold what the children left until the music's next phrase, and the music takes
//! them from there. Each head's LED ring stays off. Its brightness is the room's loudness as the ear
//! hears it, so a clap flashes it; with nothing fresh from the ear, a steady low level. While
//! the children use the pad, B held blacks it out, and either stick clicked in and held puts it
//! at full.
//!
//! When the pad becomes active, every head snaps to the one spot that is the least movement
//! for them all, and from there its left stick and its 4-way stick move the spot, each at its
//! own speed: sideways and up and down on the surface the heads face, not in pan and tilt,
//! with the sticks' directions taken as seen from the heads' menu side. They stay where they are when let go. X switches between all heads doing the same and
//! heads 2 and 4 mirroring 1 and 3, and Y to them doing the opposite; see `Control`.
//! B and the stick clicks only override brightness: everything else runs on under them. A held
//! overrides movement the same way: each head goes fast along a random path of its own while
//! the control runs on underneath, and once A is let go each comes back, as fast, to where the
//! control has it by then.
//!
//! A spot is where the beam meets a plane square to the head's base, one unit out: at
//! mid-tilt the beam is taken to point straight out of the base, and pan to turn it around
//! that line. Both are assumptions, not measurements; the heads are taken to hang alike.

use crate::patch::uking_zq02015::{
    self as head, PATCHED as HEADS, automatic_mode, color, dimmer, gobo, light_strips, reset,
    strobe,
};
use crate::music::{Movement, Music, pairs};
use crate::patch::{Capability, Channel, SLOTS};
use ear::AudioFeatures;
use std::f64::consts::FRAC_PI_2;
use std::time::{SystemTime, UNIX_EPOCH};
use thumb::Pad;

/// The brightness while the ear has nothing fresh, as a fraction of the dimmer's lit band.
const STALE_BRIGHTNESS: f64 = 0.1;
/// How far a wild head goes either side of the middle, as a fraction of the whole travel.
const PAN_REACH: f64 = 0.25;
const TILT_REACH: f64 = 0.25;
/// How fast a head goes wild while A is held, in travel per second.
const WILD_SPEED: f64 = 0.3;
/// How far from straight out the sticks take the spot, and how fast, in units of the distance
/// to the plane: as far as a drifting head tilts, 45°; the left stick four times as fast as
/// it moved pan and tilt before, and the 4-way stick four times faster still.
const SPOT_REACH: f64 = 1.0;
const STICK_SPEED: f64 = 1.2;
const FOUR_WAY_SPEED: f64 = 4.8;
/// Within this of straight out, a spot is reached by tilt alone.
const NEAR_STRAIGHT_OUT: f64 = 0.05;
/// What the motor speed channel does, in degrees a second at its fastest, 0, and its slowest,
/// 255, and evenly in between on a log scale. All three are guesses, not measurements: time a
/// pan sweep at a few values and put the truth here.
const FASTEST_DEG_S: f64 = 360.0;
const SLOWEST_DEG_S: f64 = 4.0;
/// The motors' fastest, for when the aim is streamed frame by frame: the children's control,
/// and A's wild paths.
const FASTEST: u8 = 0;

/// Where one head points, as a fraction of its pan and tilt travel, and where it drifts to.
#[derive(Clone, Copy)]
struct Aim {
    pan: f64,
    tilt: f64,
    towards: (f64, f64),
}

/// How the pad controls the heads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    /// The pad is not in use: the music runs the heads, from the phrase after it was put down.
    Automatic,
    /// The pad is in use, and every head does the same. Where becoming active leads.
    Synchronous,
    /// The pad is in use; heads 1 and 3 do the same, and 2 and 4 mirror them, left for right,
    /// with the colour and gobo halfway round the wheels from theirs. X switches between this
    /// and synchronous.
    Mirror,
    /// As mirror, but heads 2 and 4 are flipped up for down instead. Y switches between this
    /// and synchronous.
    Opposites,
}

impl Control {
    /// Where a press of X or Y leads, while the pad is active.
    fn after(self, button: char) -> Self {
        match (self, button) {
            (Control::Mirror, 'X') | (Control::Opposites, 'Y') => Control::Synchronous,
            (_, 'X') => Control::Mirror,
            (_, 'Y') => Control::Opposites,
            _ => panic!("look: no control follows a press of {button}"),
        }
    }

    /// Whether heads 2 and 4 differ from 1 and 3.
    fn split(self) -> bool {
        matches!(self, Control::Mirror | Control::Opposites)
    }
}

pub struct Look {
    /// The automatic show, counting along all the time.
    music: Music,
    /// The phrase the pad was put down in: the music takes the heads back on the next one.
    /// `None` once it has.
    music_after: Option<u64>,
    /// Where the control has each head.
    aims: [Aim; HEADS.len()],
    /// Each head's motor speed: the motors take a head to its aim, at this speed, when the
    /// music sets the aim as a target; the fastest when the aim is streamed.
    motors: [u8; HEADS.len()],
    /// Where each head is on its wild path, while A is held and until it is back.
    wild: Option<[Aim; HEADS.len()]>,
    control: Control,
    /// Which of `colours()` and `gobos()` the children chose.
    colour: usize,
    gobo: usize,
    /// The pad as last seen, so how often each trigger was pressed since is known.
    seen: Pad,
    /// The state of a xorshift generator: the drift needs no better randomness.
    random: u64,
}

impl Look {
    /// Every head in the middle, each about to drift somewhere of its own.
    pub fn new() -> Self {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("look: the clock is before 1970");
        // Xorshift never leaves zero, so the seed may not be it.
        let mut look = Self {
            music: Music::new(),
            music_after: None,
            aims: [Aim { pan: 0.5, tilt: 0.5, towards: (0.5, 0.5) }; HEADS.len()],
            motors: [FASTEST; HEADS.len()],
            wild: None,
            control: Control::Automatic,
            colour: 0,
            gobo: 0,
            seen: Pad::default(),
            random: since_epoch.as_nanos() as u64 | 1,
        };
        for i in 0..HEADS.len() {
            look.aims[i].towards = look.somewhere();
        }
        look
    }

    /// Fills `frame` with the look, `dt` seconds after the last, given what the ear heard last
    /// if that is fresh, and what is being done with the pad.
    pub fn fill(&mut self, frame: &mut [u8; SLOTS], dt: f64, heard: Option<AudioFeatures>, pad: Pad) {
        assert!(dt.is_finite() && dt >= 0.0, "look: {dt} seconds since the last frame");
        assert!(
            pad.x_button >= self.seen.x_button && pad.y_button >= self.seen.y_button,
            "look: a button count went back"
        );
        let asked = self.music.step(dt, heard);
        // The press that makes the pad active is not one made while it is.
        let control = match (self.control, pad.active) {
            (_, false) => Control::Automatic,
            (Control::Automatic, true) => Control::Synchronous,
            (mut control, true) => {
                for _ in self.seen.x_button..pad.x_button {
                    control = control.after('X');
                }
                for _ in self.seen.y_button..pad.y_button {
                    control = control.after('Y');
                }
                control
            }
        };
        if control != self.control {
            eprintln!("look: {control:?}");
            match control {
                Control::Automatic => self.music_after = Some(asked.phrase),
                Control::Synchronous => self.converge(),
                Control::Mirror => self.split(false),
                Control::Opposites => self.split(true),
            }
            self.control = control;
        }

        let colours: Vec<Capability> = colours().collect();
        let gobos: Vec<Capability> = gobos().collect();
        if pad.active {
            self.steer(dt, pad);
            self.colour = stepped(self.colour, colours.len(), self.seen.left_trigger_1, pad.left_trigger_1, self.seen.left_trigger_2, pad.left_trigger_2);
            self.gobo = stepped(self.gobo, gobos.len(), self.seen.right_trigger_1, pad.right_trigger_1, self.seen.right_trigger_2, pad.right_trigger_2);
        } else if self.music_after.is_some_and(|phrase| asked.phrase <= phrase) {
            // The heads hold what the children left them until the music's next phrase.
        } else {
            if self.music_after.take().is_some() {
                eprintln!("look: the music takes over");
                // The children start from white and open next time.
                (self.colour, self.gobo) = (0, 0);
            }
            // A new target is set once, with the motor speed that gets the head there in the
            // time asked; between targets the motors do the moving, not the frames.
            for i in 0..self.aims.len() {
                let from = self.aims[i];
                let to = match asked.movement {
                    Movement::Aims(aims) => Aim { pan: aims[i].0, tilt: aims[i].1, towards: from.towards },
                    Movement::Spots(spots) => aimed_at(spots[i], from),
                };
                if (to.pan, to.tilt) != (from.pan, from.tilt) {
                    let degrees = ((to.pan - from.pan) * head::PAN_TRAVEL)
                        .abs()
                        .max(((to.tilt - from.tilt) * head::TILT_TRAVEL).abs());
                    self.motors[i] = motor_speed(degrees / asked.travel_s);
                    self.aims[i] = to;
                }
            }
        }
        let music_has_heads = self.control == Control::Automatic && self.music_after.is_none();
        if !music_has_heads {
            self.motors = [FASTEST; HEADS.len()];
        }
        self.wild(dt, pad.active && pad.a);
        self.seen = pad;
        // What the heads show: the wild path while there is one, else where the control has them.
        let shown = self.wild.unwrap_or(self.aims);
        let motors = if self.wild.is_some() { [FASTEST; HEADS.len()] } else { self.motors };

        // Blackout wins over full.
        let level = if pad.active && pad.b {
            dimmer::OFF.min
        } else if pad.active && pad.click {
            dimmer::LEVEL.max
        } else {
            within(dimmer::LEVEL, brightness(heard))
        };
        for (i, (fixture, aim)) in HEADS.iter().zip(&shown).enumerate() {
            let (colour_band, gobo_band) = if music_has_heads {
                (asked.colours[i], asked.gobos[i])
            } else {
                // A mirroring head wears the colour and gobo halfway round the wheels.
                let (colour_index, gobo_index) = if self.control.split() && pairs(i) {
                    ((self.colour + colours.len() / 2) % colours.len(), (self.gobo + gobos.len() / 2) % gobos.len())
                } else {
                    (self.colour, self.gobo)
                };
                (colours[colour_index], gobos[gobo_index])
            };
            let head::Fixture {
                pan: pan_coarse,
                pan_fine,
                tilt: tilt_coarse,
                tilt_fine,
                color: colour,
                gobo: gobo_wheel,
                strobe: shutter,
                dimmer: dimmer_channel,
                motor_speed,
                automatic_mode: automatic,
                reset: reset_channel,
                light_strips: strips,
            } = *fixture;
            set_16_bit(frame, pan_coarse, pan_fine, aim.pan);
            set_16_bit(frame, tilt_coarse, tilt_fine, aim.tilt);
            colour.set(frame, colour_band.min);
            gobo_wheel.set(frame, gobo_band.min);
            shutter.set(frame, strobe::SHUTTER_OPEN.min);
            dimmer_channel.set(frame, level);
            motor_speed.set(frame, motors[i]);
            automatic.set(frame, automatic_mode::OTHER_CHANNELS_FUNCTION.min);
            reset_channel.set(frame, reset::NO_FUNCTION.min);
            // The ring around the lens stays off: it is garish and too bright, and has no
            // brightness of its own to turn it down with.
            strips.set(frame, light_strips::OFF.min);
        }
    }

    /// Snaps every head to their average spot: the one that takes the least movement for them
    /// all, counting a long move as worse than two short ones. For two heads, the spot halfway
    /// between theirs.
    fn converge(&mut self) {
        let count = self.aims.len() as f64;
        let spots: Vec<(f64, f64)> = self.aims.iter().map(|aim| spot(*aim)).collect();
        let x = spots.iter().map(|s| s.0).sum::<f64>() / count;
        let y = spots.iter().map(|s| s.1).sum::<f64>() / count;
        for aim in &mut self.aims {
            *aim = aimed_at((x, y), *aim);
        }
    }

    /// Puts heads 1 and 3 on head 1's spot, and snaps 2 and 4 to its mirror image: left for
    /// right, or `up_for_down`.
    fn split(&mut self, up_for_down: bool) {
        let (x, y) = spot(self.aims[0]);
        let flipped = if up_for_down { (x, -y) } else { (-x, y) };
        for i in 0..self.aims.len() {
            let spot = if pairs(i) { flipped } else { (x, y) };
            self.aims[i] = aimed_at(spot, self.aims[i]);
        }
    }

    /// Moves every head's spot the way the sticks point, each at its own speed, within reach;
    /// heads 2 and 4 left for right in mirror, up for down in opposites.
    fn steer(&mut self, dt: f64, pad: Pad) {
        let (sx, sy) = along(pad.x, pad.y, STICK_SPEED * dt);
        let (fx, fy) = along(pad.four_way_x, pad.four_way_y, FOUR_WAY_SPEED * dt);
        // The heads face whoever holds the pad with their menu side, so pushing a stick forwards
        // moves the spot the way the heads' own Y counts as down, and right the way their X
        // counts as left.
        let (dx, dy) = (-(sx + fx), -(sy + fy));
        if (dx, dy) == (0.0, 0.0) {
            return;
        }
        for i in 0..self.aims.len() {
            let aim = &mut self.aims[i];
            let flip = pairs(i);
            let dx = if self.control == Control::Mirror && flip { -dx } else { dx };
            let dy = if self.control == Control::Opposites && flip { -dy } else { dy };
            let (x, y) = spot(*aim);
            let (x, y) = (x + dx, y + dy);
            let out = x.hypot(y);
            let (x, y) = if out > SPOT_REACH { (x / out * SPOT_REACH, y / out * SPOT_REACH) } else { (x, y) };
            *aim = aimed_at((x, y), *aim);
        }
    }

    /// While A is held, sends each head fast along its own random path; once it is let go,
    /// brings each back, as fast, to where the control has it, and then hands the heads back.
    fn wild(&mut self, dt: f64, held: bool) {
        let mut wild = match self.wild.take() {
            Some(wild) => wild,
            None if held => {
                let mut wild = self.aims;
                for aim in &mut wild {
                    aim.towards = self.somewhere();
                }
                eprintln!("look: wild");
                wild
            }
            None => return,
        };
        let step = WILD_SPEED * dt;
        if held {
            for aim in &mut wild {
                let towards = aim.towards;
                if approach(aim, towards, step) {
                    aim.towards = self.somewhere();
                }
            }
            self.wild = Some(wild);
        } else {
            let mut back = true;
            for (aim, controlled) in wild.iter_mut().zip(&self.aims) {
                back &= approach(aim, (controlled.pan, controlled.tilt), step);
            }
            if back {
                eprintln!("look: back from wild");
            } else {
                self.wild = Some(wild);
            }
        }
    }

    /// A random point within reach.
    fn somewhere(&mut self) -> (f64, f64) {
        let pan = 0.5 + PAN_REACH * (2.0 * self.unit() - 1.0);
        let tilt = 0.5 + TILT_REACH * (2.0 * self.unit() - 1.0);
        (pan, tilt)
    }

    /// A random number in 0..1.
    fn unit(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The colour wheel's colours, white first: every band the definition gives a colour, so not
/// its automatic colour change.
fn colours() -> impl Iterator<Item = Capability> {
    color::ALL.iter().copied().filter(|band| band.colour.is_some())
}

/// The gobo wheel's gobos, open first: every band but its automatic rotation.
fn gobos() -> impl Iterator<Item = Capability> {
    gobo::ALL.iter().copied().filter(|band| *band != gobo::AUTOMATIC_ROTATION)
}

/// `index` of `count`, stepped on by the forward presses since and back by the backward ones,
/// round and round.
fn stepped(index: usize, count: usize, forward_was: u64, forward: u64, back_was: u64, back: u64) -> usize {
    assert!(forward >= forward_was && back >= back_was, "look: a trigger count went back");
    let steps = i128::from(forward - forward_was) - i128::from(back - back_was);
    let count = i128::try_from(count).expect("look: a wheel with too many bands");
    let index = i128::try_from(index).expect("look: an index too large");
    usize::try_from((index + steps).rem_euclid(count)).expect("look: a wheel position out of range")
}

/// The motor speed channel's value for motors that move at `deg_s` degrees a second, as near as
/// the channel goes.
fn motor_speed(deg_s: f64) -> u8 {
    assert!(deg_s.is_finite() && deg_s >= 0.0, "look: a move at {deg_s}° a second");
    if deg_s >= FASTEST_DEG_S {
        return 0;
    }
    if deg_s <= SLOWEST_DEG_S {
        return 255;
    }
    let along = (deg_s / FASTEST_DEG_S).ln() / (SLOWEST_DEG_S / FASTEST_DEG_S).ln();
    (along * 255.0).round() as u8
}

/// Moves `aim` up to `step` straight towards `to`, in pan and tilt; whether it got there.
fn approach(aim: &mut Aim, to: (f64, f64), step: f64) -> bool {
    let (to_pan, to_tilt) = (to.0 - aim.pan, to.1 - aim.tilt);
    let distance = to_pan.hypot(to_tilt);
    if distance <= step {
        (aim.pan, aim.tilt) = to;
        true
    } else {
        aim.pan += to_pan / distance * step;
        aim.tilt += to_tilt / distance * step;
        false
    }
}

/// A move of `step` the way `(x, y)` points, each -1, 0 or +1; as far on a diagonal as straight.
fn along(x: i8, y: i8, step: f64) -> (f64, f64) {
    let (x, y) = (f64::from(x), f64::from(y));
    let length = x.hypot(y);
    if length == 0.0 { (0.0, 0.0) } else { (x / length * step, y / length * step) }
}

/// Where a head's beam meets the plane one unit out from its base, as `(x, y)`.
fn spot(aim: Aim) -> (f64, f64) {
    let pan = ((aim.pan - 0.5) * head::PAN_TRAVEL).to_radians();
    let tilt = ((aim.tilt - 0.5) * head::TILT_TRAVEL).to_radians();
    assert!(tilt.abs() < FRAC_PI_2, "look: a head aimed {}° from straight out", tilt.to_degrees());
    let out = tilt.tan();
    (out * pan.cos(), out * pan.sin())
}

/// The aim that puts a head's spot at `(x, y)`, of those within its travel the nearest to
/// `from`, so the head takes the short way: pan reaches every direction more than once, and
/// tilting through straight out swings the other way round.
fn aimed_at((x, y): (f64, f64), from: Aim) -> Aim {
    let out = x.hypot(y);
    let (pan, tilt) = if out < NEAR_STRAIGHT_OUT {
        // Near straight out, a small move of the spot needs a large one of pan, so pan stays
        // and only tilt follows the spot, along the line pan points: the spot is out by less
        // than this.
        let pan = (from.pan - 0.5) * head::PAN_TRAVEL;
        let along = x * pan.to_radians().cos() + y * pan.to_radians().sin();
        (pan, along.atan().to_degrees())
    } else {
        (y.atan2(x).to_degrees(), out.atan().to_degrees())
    };
    let mut best: Option<(f64, Aim)> = None;
    for (pan, tilt) in [(pan, tilt), (pan + 180.0, -tilt)] {
        for turns in -2..=2 {
            let aim = Aim {
                pan: (pan + 360.0 * f64::from(turns)) / head::PAN_TRAVEL + 0.5,
                tilt: tilt / head::TILT_TRAVEL + 0.5,
                towards: from.towards,
            };
            if !(0.0..=1.0).contains(&aim.pan) || !(0.0..=1.0).contains(&aim.tilt) {
                continue;
            }
            let moves = ((aim.pan - from.pan) * head::PAN_TRAVEL).powi(2)
                + ((aim.tilt - from.tilt) * head::TILT_TRAVEL).powi(2);
            if best.is_none_or(|(least, _)| moves < least) {
                best = Some((moves, aim));
            }
        }
    }
    best.unwrap_or_else(|| panic!("look: no aim within the head's travel reaches ({x}, {y})")).1
}

/// The brightness the ear calls for, as a fraction of the dimmer's lit band.
fn brightness(heard: Option<AudioFeatures>) -> f64 {
    match heard {
        Some(features) => {
            let energy = features.energy;
            assert!(energy.is_finite() && energy >= 0.0, "the ear reports energy {energy}");
            // Loudness reads 0..1 nominally, and genuine peaks above 1; a peak is full.
            f64::from(energy.min(1.0))
        }
        None => STALE_BRIGHTNESS,
    }
}

/// `fraction`, 0..1, of the way through `band`. A fraction outside it is a bug in the look,
/// and is not clamped into hiding.
fn within(band: Capability, fraction: f64) -> u8 {
    assert!((0.0..=1.0).contains(&fraction), "{fraction} of {} is outside 0..1", band.name);
    let span = f64::from(band.max - band.min);
    band.min + (fraction * span).round() as u8
}

/// `fraction`, 0..1, of a 16-bit channel pair.
fn set_16_bit(frame: &mut [u8; SLOTS], coarse: Channel, fine: Channel, fraction: f64) {
    assert!((0.0..=1.0).contains(&fraction), "position {fraction} is outside 0..1");
    let value = (fraction * f64::from(u16::MAX)).round() as u16;
    let [high, low] = value.to_be_bytes();
    coarse.set(frame, high);
    fine.set(frame, low);
}

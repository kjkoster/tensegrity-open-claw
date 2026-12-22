//! The look: every head white, open gobo, until the children choose otherwise: while the pad
//! is active, left trigger 1 and 2 step forwards and back through the colour wheel's colours,
//! and right trigger 1 and 2 through the gobo wheel's gobos, open among them. When it goes
//! inactive, white and open return. Its brightness is the room's loudness as the ear
//! hears it, so a clap flashes it; with nothing fresh from the ear, a steady low level. While
//! the children use the pad, B held blacks it out, and either stick clicked in and held puts it
//! at full.
//!
//! When the pad becomes active, every head snaps to the one spot that is the least movement
//! for them all, and from there its left stick and its 4-way stick move the spot, each at its
//! own speed: sideways and up and down on the surface the heads face, not in pan and tilt.
//! They stay where they are when let go. Otherwise each head drifts on its own, slowly,
//! towards one random aim after another, starting from wherever the sticks left it.
//!
//! A spot is where the beam meets a plane square to the head's base, one unit out: at
//! mid-tilt the beam is taken to point straight out of the base, and pan to turn it around
//! that line. Both are assumptions, not measurements; the heads are taken to hang alike.

use crate::patch::uking_zq02015::{
    self as head, PATCHED as HEADS, automatic_mode, color, dimmer, gobo, light_strips, reset,
    strobe,
};
use crate::patch::{Capability, Channel, SLOTS};
use ear::AudioFeatures;
use std::f64::consts::FRAC_PI_2;
use std::time::{SystemTime, UNIX_EPOCH};
use thumb::Pad;

/// The brightness while the ear has nothing fresh, as a fraction of the dimmer's lit band.
const STALE_BRIGHTNESS: f64 = 0.1;
/// How far a drifting head goes either side of the middle, as a fraction of the whole travel.
const PAN_REACH: f64 = 0.25;
const TILT_REACH: f64 = 0.25;
/// How fast a head drifts, in travel per second.
const DRIFT_SPEED: f64 = 0.02;
/// How far from straight out the sticks take the spot, and how fast, in units of the distance
/// to the plane: as far as a drifting head tilts, 45°; the left stick four times as fast as
/// it moved pan and tilt before, and the 4-way stick four times faster still.
const SPOT_REACH: f64 = 1.0;
const STICK_SPEED: f64 = 1.2;
const FOUR_WAY_SPEED: f64 = 4.8;
/// Within this of straight out, a spot is reached by tilt alone.
const NEAR_STRAIGHT_OUT: f64 = 0.05;
/// Motor speed 0 is the motors' fastest, so they follow the aim as it is sent, frame by frame.
const MOTOR_SPEED: u8 = 0;

/// Where one head points, as a fraction of its pan and tilt travel, and where it drifts to.
#[derive(Clone, Copy)]
struct Aim {
    pan: f64,
    tilt: f64,
    towards: (f64, f64),
}

pub struct Look {
    aims: [Aim; HEADS.len()],
    /// Whether the pad was active at the last frame, so its becoming active is seen.
    steering: bool,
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
            aims: [Aim { pan: 0.5, tilt: 0.5, towards: (0.5, 0.5) }; HEADS.len()],
            steering: false,
            colour: 0,
            gobo: 0,
            seen: Pad::default(),
            random: since_epoch.as_nanos() as u64 | 1,
        };
        look.scatter();
        look
    }

    /// Fills `frame` with the look, `dt` seconds after the last, given what the ear heard last
    /// if that is fresh, and what is being done with the pad.
    pub fn fill(&mut self, frame: &mut [u8; SLOTS], dt: f64, heard: Option<AudioFeatures>, pad: Pad) {
        assert!(dt.is_finite() && dt >= 0.0, "look: {dt} seconds since the last frame");
        match (self.steering, pad.active) {
            (false, true) => self.converge(),
            (true, false) => self.scatter(),
            _ => {}
        }
        self.steering = pad.active;
        if pad.active {
            self.steer(dt, pad);
            let colours = colours().count();
            let gobos = gobos().count();
            self.colour = stepped(self.colour, colours, self.seen.left_trigger_1, pad.left_trigger_1, self.seen.left_trigger_2, pad.left_trigger_2);
            self.gobo = stepped(self.gobo, gobos, self.seen.right_trigger_1, pad.right_trigger_1, self.seen.right_trigger_2, pad.right_trigger_2);
        } else {
            self.drift(dt);
            (self.colour, self.gobo) = (0, 0);
        }
        self.seen = pad;
        let colour_band = colours().nth(self.colour).expect("look: a colour beyond the wheel");
        let gobo_band = gobos().nth(self.gobo).expect("look: a gobo beyond the wheel");

        // Blackout wins over full.
        let level = if pad.active && pad.b {
            dimmer::OFF.min
        } else if pad.active && pad.click {
            dimmer::LEVEL.max
        } else {
            within(dimmer::LEVEL, brightness(heard))
        };
        for (fixture, aim) in HEADS.iter().zip(&self.aims) {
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
            motor_speed.set(frame, MOTOR_SPEED);
            automatic.set(frame, automatic_mode::OTHER_CHANNELS_FUNCTION.min);
            reset_channel.set(frame, reset::NO_FUNCTION.min);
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

    /// Gives each head somewhere new of its own to drift to, from where the stick left it.
    fn scatter(&mut self) {
        for i in 0..self.aims.len() {
            self.aims[i].towards = self.somewhere();
        }
    }

    /// Moves every head's spot the way the sticks point, each at its own speed, within reach.
    fn steer(&mut self, dt: f64, pad: Pad) {
        let (sx, sy) = along(pad.x, pad.y, STICK_SPEED * dt);
        let (fx, fy) = along(pad.four_way_x, pad.four_way_y, FOUR_WAY_SPEED * dt);
        let (dx, dy) = (sx + fx, sy + fy);
        if (dx, dy) == (0.0, 0.0) {
            return;
        }
        for aim in &mut self.aims {
            let (x, y) = spot(*aim);
            let (x, y) = (x + dx, y + dy);
            let out = x.hypot(y);
            let (x, y) = if out > SPOT_REACH { (x / out * SPOT_REACH, y / out * SPOT_REACH) } else { (x, y) };
            *aim = aimed_at((x, y), *aim);
        }
    }

    /// Moves each head towards where it drifts to, and picks somewhere new once it is there.
    fn drift(&mut self, dt: f64) {
        let step = DRIFT_SPEED * dt;
        for i in 0..self.aims.len() {
            let aim = self.aims[i];
            let (to_pan, to_tilt) = (aim.towards.0 - aim.pan, aim.towards.1 - aim.tilt);
            let distance = to_pan.hypot(to_tilt);
            if distance <= step {
                self.aims[i].pan = aim.towards.0;
                self.aims[i].tilt = aim.towards.1;
                self.aims[i].towards = self.somewhere();
            } else {
                self.aims[i].pan += to_pan / distance * step;
                self.aims[i].tilt += to_tilt / distance * step;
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

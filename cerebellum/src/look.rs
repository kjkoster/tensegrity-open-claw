//! The look: every head white, open gobo, sweeping slowly in pan and tilt, well inside its
//! travel, which is not measured. Its brightness is the room's loudness as the ear hears it, so
//! a clap flashes it; with nothing fresh from the ear, a steady low level.

use crate::patch::uking_zq02015::{
    self as head, PATCHED as HEADS, automatic_mode, color, dimmer, gobo, light_strips, reset,
    strobe,
};
use crate::patch::{Capability, Channel, SLOTS};
use ear::AudioFeatures;
use std::f64::consts::TAU;

/// The brightness while the ear has nothing fresh, as a fraction of the dimmer's lit band.
const STALE_BRIGHTNESS: f64 = 0.1;
/// How far the sweep goes either side of the middle, as a fraction of the whole travel.
const PAN_REACH: f64 = 0.25;
const TILT_REACH: f64 = 0.15;
/// One swing there and back, in seconds. Different, so the beams trace a slow figure rather
/// than a line.
const PAN_PERIOD: f64 = 30.0;
const TILT_PERIOD: f64 = 19.0;
/// Motor speed 0 is the motors' fastest, so they follow the sweep as it is sent, frame by frame.
const MOTOR_SPEED: u8 = 0;

/// Fills `frame` with the look `seconds` after it started, given what the ear heard last, if
/// that is fresh.
pub fn fill(frame: &mut [u8; SLOTS], seconds: f64, heard: Option<AudioFeatures>) {
    let pan = 0.5 + PAN_REACH * (TAU * seconds / PAN_PERIOD).sin();
    let tilt = 0.5 + TILT_REACH * (TAU * seconds / TILT_PERIOD).sin();
    let brightness = match heard {
        Some(features) => {
            let energy = features.energy;
            assert!(energy.is_finite() && energy >= 0.0, "the ear reports energy {energy}");
            // Loudness reads 0..1 nominally, and genuine peaks above 1; a peak is full.
            f64::from(energy.min(1.0))
        }
        None => STALE_BRIGHTNESS,
    };
    for fixture in &HEADS {
        let head::Fixture {
            pan: pan_coarse,
            pan_fine,
            tilt: tilt_coarse,
            tilt_fine,
            color: colour,
            gobo: gobo_wheel,
            strobe: shutter,
            dimmer: level,
            motor_speed,
            automatic_mode: automatic,
            reset: reset_channel,
            light_strips: strips,
        } = *fixture;
        set_16_bit(frame, pan_coarse, pan_fine, pan);
        set_16_bit(frame, tilt_coarse, tilt_fine, tilt);
        colour.set(frame, color::WHITE.min);
        gobo_wheel.set(frame, gobo::OPEN.min);
        shutter.set(frame, strobe::SHUTTER_OPEN.min);
        level.set(frame, within(dimmer::LEVEL, brightness));
        motor_speed.set(frame, MOTOR_SPEED);
        automatic.set(frame, automatic_mode::OTHER_CHANNELS_FUNCTION.min);
        reset_channel.set(frame, reset::NO_FUNCTION.min);
        strips.set(frame, light_strips::OFF.min);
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

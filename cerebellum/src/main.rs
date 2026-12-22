//! Cerebellum: the New Year's party show, on `riverrain`. It logs the patch it was built with
//! at start, and sends one look whose brightness follows the room's loudness, heard through the
//! system's default input, through the DMX widget. It logs what is done with the gamepad.

use latest::Latest;
use patch::SLOTS;
use std::thread;
use std::time::{Duration, Instant};

mod dmx_piggy;
mod latest;
mod look;

// `patch`, generated from clockwork.qxw and fixtures/ by build.rs. The look uses only part of it.
#[allow(dead_code)]
mod patch {
    include!(concat!(env!("OUT_DIR"), "/patch.rs"));
}

/// Frames a second, as the cabinet sends them: under the widget's ~23 ms wire frame, so none
/// is replaced before it goes out.
const FRAME_RATE_HZ: u64 = 40;

fn main() {
    for fixture in patch::PATCH {
        eprintln!("patch: {} — {}, {}", fixture.name, fixture.model, fixture.mode);
        for (channel, slot) in fixture.channels {
            // DMX addresses count from 1.
            eprintln!("    {:>3}  {channel}", slot + 1);
        }
    }

    let period = Duration::from_micros(1_000_000 / FRAME_RATE_HZ);
    let frames = Latest::new([0u8; SLOTS]);
    dmx_piggy::spawn(frames.clone(), period);
    let heard = ear::spawn();
    thumb::spawn();

    // The frame loop: every slot not filled stays at zero.
    let started = Instant::now();
    let mut next = started;
    loop {
        let mut frame = [0u8; SLOTS];
        look::fill(&mut frame, started.elapsed().as_secs_f64(), heard.fresh());
        frames.publish(frame);
        next += period;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => thread::sleep(wait),
            None => {
                eprintln!("frame loop: {:?} behind; counting again from now", next.elapsed());
                next = Instant::now();
            }
        }
    }
}

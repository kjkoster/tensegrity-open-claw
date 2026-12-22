//! Cerebellum: the New Year's party show, on `riverrain`. It logs the patch it was built with
//! at start, and sends one look through the DMX widget: its brightness follows the room's
//! loudness, heard through the system's default input, and the children's gamepad steers the
//! heads and blacks them out; what that look does is in `look.rs`.

use latest::Latest;
use look::Look;
use patch::SLOTS;
use std::thread;
use std::time::{Duration, Instant};

mod dmx_piggy;
mod latest;
mod look;
mod music;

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
    let thumb = thumb::spawn();

    // The frame loop: every slot not filled stays at zero.
    let mut look = Look::new();
    let mut last = Instant::now();
    let mut next = last;
    loop {
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64();
        last = now;
        let mut frame = [0u8; SLOTS];
        look.fill(&mut frame, dt, heard.fresh(), thumb.pad());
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

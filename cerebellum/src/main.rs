//! Cerebellum: the New Year's party show, on `riverrain`. It logs the patch it was built with
//! at start, and sends one look through the DMX widget: the music runs it, heard through the
//! Focusrite's loopback, whose routing `focusrite.rs` owns, and the children's gamepad takes it
//! over; what that look does is in `look.rs`.

use latest::Latest;
use look::Look;
use patch::SLOTS;
use std::thread;
use std::time::{Duration, Instant};

mod dmx_piggy;
mod focusrite;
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

/// What the ear listens to: the Focusrite's loopback, recording channels 17 and 18, which
/// `focusrite` routes the Mac's first pair to; or, given `--microphone`, the system's default
/// input. Anything else given is a mistake.
fn ear_input() -> ear::Input {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [] => ear::Input::Named { name: focusrite::CORE_AUDIO_NAME, channels: 16..18 },
        [only] if only == "--microphone" => ear::Input::Default,
        _ => panic!("cerebellum takes no arguments but --microphone, not {arguments:?}"),
    }
}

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
    dmx_piggy::spawn(frames.clone());
    focusrite::spawn();
    let heard = ear::spawn(ear_input());
    let thumb = thumb::spawn();

    // The frame loop, whose clock paces the widget too: every slot not filled stays at zero.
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

//! The ear: listens to an audio input on its own thread, and hands whoever asks what it hears
//! as [`AudioFeatures`].
//!
//! Capture (`capture`) reads the system's default input through cpal and cuts it into mono
//! blocks; per-block feature extraction (`pipeline`, with its DSP building blocks in `dsp`)
//! turns each into a fresh `AudioFeatures`. That snapshot is the contract between the ear and
//! its listener: one `Copy` struct across a latest-value seam. The ear never waits on the
//! listener, and the listener never waits on the ear.
//!
//! Back from `last-version-with-ear`, where it lived in `cortex` and captured through ALSA.
//! The analysis is as it was; the capture is new, and portable.

mod capture;
mod config;
mod dsp;
mod pipeline;

use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Starts the ear on its own thread, listening to the system's default input, and returns
/// what it hears.
pub fn spawn() -> Heard {
    let heard = Heard(Arc::new(Mutex::new(None)));
    capture::spawn(heard.clone());
    heard
}

/// What the ear heard last. Cheap to clone; reading it never waits on the ear for longer than
/// a copy.
#[derive(Clone)]
pub struct Heard(Arc<Mutex<Option<AudioFeatures>>>);

impl Heard {
    /// The latest snapshot, or `None` if the ear has heard nothing yet or what it heard last
    /// is stale: a capture that has stalled must not read as the last thing it heard.
    pub fn fresh(&self) -> Option<AudioFeatures> {
        // A poisoned lock means a thread panicked holding it, which under `panic = "abort"`
        // cannot happen; if it ever does, that is a bug to see.
        let latest = *self.0.lock().expect("ear: poisoned");
        latest.filter(|features| features.at.elapsed() <= config::STALE)
    }

    fn publish(&self, features: AudioFeatures) {
        *self.0.lock().expect("ear: poisoned") = Some(features);
    }
}

/// One block's worth of what the ear hears. Levels are nominally 0..1, after the noise floor
/// and the AGC; genuine peaks may read up to `NORM_HEADROOM`.
#[derive(Clone, Copy, Debug)]
pub struct AudioFeatures {
    /// When the block was processed.
    pub at: Instant,
    /// Onsets since the input was opened. A counter survives latest-value snapshots where a
    /// flag would be missed between two reads.
    pub onset_count: u64,
    /// 0..1, fading between silence and music.
    pub music_amount: f32,
    /// The state machine's discrete call: music, or silence.
    pub music: bool,
    /// Broadband loudness, fast enough that a beat shows: the state machine's input.
    pub energy: f32,
    pub noise_floor: f32,
    /// The slow loudness reference: rises quickly to peaks, decays over half a minute.
    pub agc_ref: f32,
}

//! The ear: listens to an audio input on its own thread, and hands whoever asks what it hears
//! as [`AudioFeatures`].
//!
//! Capture (`capture`) reads the system's default input through cpal and cuts it into mono
//! blocks; per-block feature extraction (`pipeline`, with its DSP building blocks in `dsp`,
//! the tempo in `tempo` and new sections in `sections`) turns each into a fresh
//! `AudioFeatures`. That snapshot is the contract between the ear and its listener: one
//! `Copy` struct across a latest-value seam. The ear never waits on the listener, and the
//! listener never waits on the ear.
//!
//! Back from `last-version-with-ear`, where it lived in `cortex` and captured through ALSA.
//! Its loudness and onsets are as they were there; its tone, onset rate and tempo come back
//! from before commit `9742bf4`, which removed them as unused, without the FFT statistics
//! nothing here uses. Sections, and lining the beat up with what is heard, are new; so is
//! the capture, which is portable.

mod bands;
mod capture;
mod config;
mod dsp;
mod pipeline;
mod sections;
mod tempo;

use std::sync::{Arc, Mutex};
use std::time::Instant;

/// How many beats into a new section the ear hears it: the section started this many beats
/// before `section_count` went up.
pub const SECTION_HEARD_AFTER_BEATS: u64 = config::SECTION_RECENT_BEATS as u64;

/// Starts the ear on its own thread, listening to the system's default input, and returns
/// what it hears.
pub fn spawn(input: Input) -> Heard {
    let heard = Heard(Arc::new(Mutex::new(None)));
    capture::spawn(heard.clone(), input);
    heard
}

/// What the ear listens to.
#[derive(Clone, Debug)]
pub enum Input {
    /// The system's default input, all its channels mixed to one.
    Default,
    /// The input device whose name contains `name`, and of its channels only those in
    /// `channels`, counted from 0, mixed to one: an audio interface's loopback, say.
    Named { name: &'static str, channels: std::ops::Range<usize> },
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
    /// Loudness lately: `energy`, 0..1, averaged over several seconds.
    pub loudness_lately: f32,
    /// Onsets a second, over the last several seconds.
    pub onset_rate: f32,
    /// -1..+1: how bright the music has sounded lately, its high band against its low; held
    /// through silence. A microphone hears little bass, so this reads bright of the music.
    pub tone: f32,
    /// Beats per minute, 0 until the first estimate; held through silence.
    pub bpm: f32,
    /// 0..1: how sure the ear is of `bpm` now; 0 in silence.
    pub tempo_confidence: f32,
    /// 0..1: how far through the current beat it is.
    pub beat_phase: f32,
    /// Beats since the input was opened, a counter like `onset_count`.
    pub beat_count: u64,
    /// New sections heard since the input was opened, a counter: a drop, a breakdown, a new
    /// part. Heard a couple of beats in; a new section starts on a downbeat.
    pub section_count: u64,
    pub noise_floor: f32,
    /// The slow loudness reference: rises quickly to peaks, decays over half a minute.
    pub agc_ref: f32,
}

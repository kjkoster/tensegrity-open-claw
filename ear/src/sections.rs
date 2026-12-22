//! Sections: where the music changes, a drop, a breakdown, a new part. Heard beat by beat: the
//! last few beats against the ones before them, in loudness, in punch (how hard its onsets
//! hit) and in brightness. A change in those, together, that is large enough, and not too
//! soon after the last, is a new section; it is heard a couple of beats in, since it takes
//! those beats to tell a change from a single hit.
//!
//! The ear knows where the beat is, but not which beat is the first of a bar: kicks on every
//! beat sound alike. A new section starts on a downbeat, so it is the ear's best guess at one.

use crate::config as cfg;
use std::collections::VecDeque;

const EPS: f32 = 1e-6;

/// One beat as heard: its loudness, punch and brightness, averaged over the beat.
#[derive(Clone, Copy)]
struct Beat {
    loudness: f32,
    punch: f32,
    brightness: f32,
}

pub struct Sections {
    /// Sums over the beat being heard.
    loudness: f32,
    punch: f32,
    brightness: f32,
    blocks: u32,
    /// The beats heard, the newest last.
    beats: VecDeque<Beat>,
    since_last: u64,
    /// Beats heard since the track started.
    since_start: u64,
    count: u64,
}

impl Sections {
    pub fn new() -> Self {
        Self {
            loudness: 0.0,
            punch: 0.0,
            brightness: 0.0,
            blocks: 0,
            beats: VecDeque::new(),
            since_last: cfg::SECTION_MIN_BEATS,
            since_start: 0,
            count: 0,
        }
    }

    /// Forgets the beats heard, for a new track: the change into it is no section of it.
    pub fn restart(&mut self) {
        self.beats.clear();
        (self.loudness, self.punch, self.brightness, self.blocks) = (0.0, 0.0, 0.0, 0);
        self.since_last = 0;
        self.since_start = 0;
    }

    /// Takes one block's loudness, onset strength, and brightness, -1..+1.
    pub fn hear(&mut self, loudness: f32, punch: f32, brightness: f32) {
        self.loudness += loudness;
        self.punch += punch;
        self.brightness += brightness;
        self.blocks += 1;
    }

    /// Closes the beat being heard, when the beat comes round while the ear is sure of the
    /// tempo; returns the sections heard so far, a counter.
    pub fn beat(&mut self) -> u64 {
        if self.blocks == 0 {
            return self.count;
        }
        let blocks = self.blocks as f32;
        self.beats.push_back(Beat {
            loudness: self.loudness / blocks,
            punch: self.punch / blocks,
            brightness: self.brightness / blocks,
        });
        (self.loudness, self.punch, self.brightness, self.blocks) = (0.0, 0.0, 0.0, 0);
        let kept = cfg::SECTION_RECENT_BEATS + cfg::SECTION_BEFORE_BEATS;
        while self.beats.len() > kept {
            self.beats.pop_front();
        }
        self.since_last += 1;
        self.since_start += 1;
        if self.beats.len() < kept
            || self.since_last < cfg::SECTION_MIN_BEATS
            || self.since_start < cfg::SECTION_SETTLING_BEATS
        {
            return self.count;
        }
        let heard: Vec<Beat> = self.beats.iter().copied().collect();
        let (before, recent) = heard.split_at(cfg::SECTION_BEFORE_BEATS);
        let mean = |beats: &[Beat], of: fn(&Beat) -> f32| beats.iter().map(of).sum::<f32>() / beats.len() as f32;
        let ratio = |of: fn(&Beat) -> f32| ((mean(recent, of) + EPS) / (mean(before, of) + EPS)).ln().abs();
        let change = ratio(|b| b.loudness)
            + ratio(|b| b.punch)
            + (mean(recent, |b| b.brightness) - mean(before, |b| b.brightness)).abs();
        if change >= cfg::SECTION_CHANGE {
            self.count += 1;
            self.since_last = 0;
            eprintln!(
                "ear: a new section: loudness {:.2} → {:.2}, punch {:.3} → {:.3}, brightness {:+.2} → {:+.2}",
                mean(before, |b| b.loudness),
                mean(recent, |b| b.loudness),
                mean(before, |b| b.punch),
                mean(recent, |b| b.punch),
                mean(before, |b| b.brightness),
                mean(recent, |b| b.brightness),
            );
        }
        self.count
    }
}

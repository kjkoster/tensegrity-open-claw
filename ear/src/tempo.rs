//! Tempo: how fast the beat is, how sure the ear is of it, and where in the beat it is now.
//!
//! The onset strength of the last few bars is searched for the period at which it best
//! repeats itself: its autocorrelation, at every lag between the slowest and fastest tempo
//! taken, with the peak refined between lags, since one block is a coarse step at dance
//! tempos. Half and double tempo are folded towards the range dance music lives in. How far
//! the best period stands out of the rest is how sure the ear is.
//!
//! Where the beat falls is found the same way: the offset at which a comb at that period
//! catches the most onset strength is when the last beat was. The beat runs on between
//! estimates at its tempo, and each estimate pulls it partly into line, so it does not jump.
//! It only ever moves forwards, so a beat is counted once.
//!
//! Brought back from `cortex`'s ear, which estimated the tempo the same way but at whole
//! lags, and ran the beat on the clock without ever lining it up with what it heard.

use crate::config as cfg;
use std::collections::VecDeque;

const EPS: f32 = 1e-9;

/// What the ear knows of the tempo.
#[derive(Clone, Copy, Debug, Default)]
pub struct TempoOut {
    /// Beats per minute; 0 until the first estimate.
    pub bpm: f32,
    /// 0..1: how sure the ear is of `bpm` now. 0 in silence.
    pub confidence: f32,
    /// 0..1: how far through the current beat it is.
    pub phase: f32,
    /// Beats so far, counted as the phase comes round.
    pub beats: u64,
}

pub struct Tempo {
    block_rate: f32,
    /// Onset strength, one per block, the newest last.
    strengths: VecDeque<f32>,
    capacity: usize,
    since_estimate_s: f32,
    out: TempoOut,
    /// A tempo too far from the current one to take at once, and how long it has held.
    pending_bpm: f32,
    pending_s: f32,
}

impl Tempo {
    pub fn new(block_rate: f32) -> Self {
        let capacity = (cfg::TEMPO_WINDOW_S * block_rate) as usize;
        let slowest_lag = (block_rate * 60.0 / cfg::BPM_MIN).ceil() as usize;
        assert!(
            capacity > slowest_lag + 1,
            "ear: a tempo window of {capacity} blocks cannot hold a beat of {slowest_lag}"
        );
        Self {
            block_rate,
            strengths: VecDeque::with_capacity(capacity),
            capacity,
            since_estimate_s: 0.0,
            out: TempoOut::default(),
            pending_bpm: 0.0,
            pending_s: 0.0,
        }
    }

    /// Forgets what it heard, for a new track; the last tempo stays, unsure, until a new one
    /// is found.
    pub fn restart(&mut self) {
        self.strengths.clear();
        self.since_estimate_s = 0.0;
        self.pending_bpm = 0.0;
        self.pending_s = 0.0;
        self.out.confidence = 0.0;
    }

    /// Takes one block's onset strength, `dt` seconds long, while the ear hears music or not.
    pub fn update(&mut self, strength: f32, dt: f32, music: bool) -> TempoOut {
        if music {
            if self.strengths.len() == self.capacity {
                self.strengths.pop_front();
            }
            self.strengths.push_back(strength);
            self.since_estimate_s += dt;
            if self.since_estimate_s >= cfg::TEMPO_INTERVAL_S {
                self.since_estimate_s = 0.0;
                self.estimate();
            }
        } else {
            self.out.confidence = 0.0;
        }
        if self.out.bpm > 0.0 {
            self.advance(dt * self.out.bpm / 60.0);
        }
        self.out
    }

    /// Moves the beat on by `beats`, counting each one it comes round.
    fn advance(&mut self, beats: f32) {
        assert!(beats >= 0.0, "ear: the beat may only move forwards, not by {beats}");
        self.out.phase += beats;
        while self.out.phase >= 1.0 {
            self.out.phase -= 1.0;
            self.out.beats += 1;
        }
    }

    fn estimate(&mut self) {
        let len = self.strengths.len();
        if (len as f32) < cfg::TEMPO_MIN_WINDOW_S * self.block_rate {
            return;
        }
        let mean = self.strengths.iter().sum::<f32>() / len as f32;
        let x: Vec<f32> = self.strengths.iter().map(|s| s - mean).collect();
        let energy: f32 = x.iter().map(|v| v * v).sum();
        if energy < EPS {
            self.out.confidence = 0.0;
            return;
        }
        let r = |lag: usize| -> f32 {
            if lag == 0 || lag >= len {
                return 0.0;
            }
            x[lag..].iter().zip(&x[..len - lag]).map(|(a, b)| a * b).sum::<f32>() / energy
        };
        let lag_of = |bpm: f32| self.block_rate * 60.0 / bpm;
        let shortest = lag_of(cfg::BPM_MAX).floor() as usize;
        let longest = (lag_of(cfg::BPM_MIN).ceil() as usize).min(len - 1);

        // The best lag, and how far it stands out of the rest.
        let (mut best, mut best_r, mut sum_r) = (shortest, f32::MIN, 0.0f32);
        for lag in shortest..=longest {
            let value = r(lag);
            sum_r += value;
            if value > best_r {
                (best, best_r) = (lag, value);
            }
        }
        let mean_r = sum_r / (longest - shortest + 1) as f32;
        let confidence = ((best_r - mean_r) / (1.0 - mean_r).max(EPS)).clamp(0.0, 1.0);

        // The peak between lags: a parabola through the best and its neighbours.
        let refined = |lag: usize| -> f32 {
            let (before, at, after) = (r(lag - 1), r(lag), r(lag + 1));
            let curve = before - 2.0 * at + after;
            let shift = if curve < 0.0 { (0.5 * (before - after) / curve).clamp(-0.5, 0.5) } else { 0.0 };
            lag as f32 + shift
        };

        // Half and double tempo, folded towards the preferred range.
        let bpm = 60.0 * self.block_rate / refined(best);
        let mut chosen = (bpm, f32::MIN);
        for candidate in [bpm, bpm * 2.0, bpm / 2.0] {
            if !(cfg::BPM_MIN..=cfg::BPM_MAX).contains(&candidate) {
                continue;
            }
            let lag = lag_of(candidate).round() as usize;
            if lag <= 1 || lag + 1 >= len {
                continue;
            }
            let bias = if (cfg::BPM_PREF_MIN..=cfg::BPM_PREF_MAX).contains(&candidate) {
                cfg::BPM_PREF_BIAS
            } else {
                1.0
            };
            let score = r(lag) * bias;
            if score > chosen.1 {
                chosen = (60.0 * self.block_rate / refined(lag), score);
            }
        }
        let candidate = chosen.0;

        // A tempo near the current one is taken at once; a jump only when sure, or once held.
        if (candidate - self.out.bpm).abs() < cfg::TEMPO_NEAR_BPM || confidence > cfg::TEMPO_SURE {
            self.out.bpm = candidate;
            self.pending_s = 0.0;
        } else if (candidate - self.pending_bpm).abs() < cfg::TEMPO_NEAR_BPM {
            self.pending_s += cfg::TEMPO_INTERVAL_S;
            if self.pending_s >= cfg::TEMPO_PERSIST_S {
                self.out.bpm = candidate;
                self.pending_s = 0.0;
            }
        } else {
            self.pending_bpm = candidate;
            self.pending_s = 0.0;
        }
        self.out.confidence = confidence;
        if self.out.bpm > 0.0 {
            self.align();
        }
    }

    /// Pulls the beat towards where the onsets put it.
    fn align(&mut self) {
        let len = self.strengths.len();
        let period = self.block_rate * 60.0 / self.out.bpm;
        // The comb's catch at each offset back from now, in blocks, at which the last beat
        // may have been.
        let mut best = (0usize, f32::MIN);
        for offset in 0..period.ceil() as usize {
            let mut catch = 0.0f32;
            let mut back = offset as f32;
            while (back.round() as usize) < len {
                catch += self.strengths[len - 1 - back.round() as usize];
                back += period;
            }
            if catch > best.1 {
                best = (offset, catch);
            }
        }
        let heard = best.0 as f32 / period;
        // The error, as the shorter way round the beat.
        let error = (heard - self.out.phase + 0.5).rem_euclid(1.0) - 0.5;
        let pull = cfg::BEAT_PULL * error;
        if pull > 0.0 {
            self.advance(pull);
        } else {
            // Back would count a beat twice; it waits at the start of the beat instead.
            self.out.phase = (self.out.phase + pull).max(0.0);
        }
    }
}

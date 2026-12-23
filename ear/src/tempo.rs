//! Tempo: how fast the beat is, how sure the ear is of it, and where in the beat it is now.
//!
//! Every tempo the ear takes is a candidate, in small steps from the slowest to the fastest,
//! and every candidate is tried at every phase as a grid of beats laid over the last few bars
//! of flux. A grid scores by how much of the flux lands on its beats, and by how strongly the
//! low and high parts take turns on them: a backbeat, kicks on one and three, snares on two
//! and four. Half tempo lands only on kicks or only on snares, three halves on the off-beats
//! between, and neither takes turns, so the backbeat tells the beat from its relatives where
//! the beats' strength alone does not. Each candidate's best grid is weighed by how likely the
//! tempo is for dancing, which peaks near a brisk walk and falls off either side.
//!
//! What fits is remembered: each candidate's score is smoothed over the estimates, and the
//! best remembered is the tempo. A track's tempo seldom changes, so the memory steadies it
//! through fills and breaks; a new track's tempo overtakes the old as the old stops fitting.
//! A tempo far from the current one must clearly beat it in the memory to replace it. A
//! window with much weaker onsets than the track's usual, a breakdown, has no beat to go by:
//! the tempo is held, unsure, and nothing is remembered until the onsets come back.
//!
//! How sure the ear is is how far the tempo is remembered as fitting better than its rival,
//! the best of the tempos that would not beat with it.
//!
//! The beat runs on between estimates at its tempo, and each estimate pulls it partly into line
//! with the grid that scores best at that tempo, near where it is, so it does not jump; it
//! moves somewhere else only once that has scored clearly better for a while. It only ever
//! moves forwards, so a beat is counted once.

use crate::bands::Flux;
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
    /// The flux's low and high parts, and whether there was an onset, one per block, the
    /// newest last.
    low: VecDeque<f32>,
    high: VecDeque<f32>,
    onsets: VecDeque<bool>,
    capacity: usize,
    since_estimate_s: f32,
    out: TempoOut,
    /// The candidate tempos, and how well each has fitted lately; the memory is empty until the
    /// track's first estimate.
    candidates: Vec<f32>,
    memory: Vec<f32>,
    /// How long somewhere away from the beat has scored clearly better than near it.
    elsewhere_s: f32,
    /// The track's usual onsets a block, while there is music; `None` until its first window.
    usual: Option<f32>,
}

/// The flux of a window, each part against its own mean, so a part's level does not count.
struct Window {
    all: Vec<f32>,
    low: Vec<f32>,
    high: Vec<f32>,
}

/// A value at a fractional index, between its neighbours.
fn between(values: &[f32], position: f32) -> f32 {
    let i = position.floor() as usize;
    let frac = position - i as f32;
    if i + 1 < values.len() { values[i] * (1.0 - frac) + values[i + 1] * frac } else { values[i] }
}

/// Values against their mean; all 0 if their mean is.
fn against_mean<'a>(values: impl ExactSizeIterator<Item = &'a f32> + Clone) -> Vec<f32> {
    let len = values.len();
    let mean = values.clone().sum::<f32>() / len as f32;
    if mean < EPS { vec![0.0; len] } else { values.map(|v| v / mean).collect() }
}

impl Window {
    /// How well a grid of beats `period` blocks apart, the last of them `offset` blocks before
    /// the window's end, fits: the flux on its beats, beyond the window's mean, and how
    /// strongly the low and high parts take turns on them. `None` for a grid of too few beats.
    fn fit(&self, period: f32, offset: f32) -> Option<f32> {
        let last = (self.all.len() - 1) as f32;
        let (mut on, mut turns, mut beats) = (0.0f32, 0.0f32, 0usize);
        let positions = (0..).map(|k| offset + k as f32 * period).take_while(|&back| back <= last).map(|back| last - back);
        for (k, position) in positions.enumerate() {
            on += between(&self.all, position);
            let kick_or_snare = between(&self.low, position) - between(&self.high, position);
            turns += if k % 2 == 0 { kick_or_snare } else { -kick_or_snare };
            beats = k + 1;
        }
        if beats < cfg::TEMPO_MIN_BEATS {
            return None;
        }
        let beats = beats as f32;
        Some((on / beats - 1.0).max(0.0) + cfg::BACKBEAT_WEIGHT * turns.abs() / beats)
    }

    /// Every grid of beats `period` blocks apart, one a phase step: the offset of its last beat
    /// back from the window's end, in blocks, and how well it fits.
    fn grids(&self, period: f32) -> impl Iterator<Item = (f32, f32)> + '_ {
        let steps = (period / cfg::TEMPO_PHASE_STEP_BLOCKS).ceil() as usize;
        (0..steps).filter_map(move |step| {
            let offset = step as f32 * cfg::TEMPO_PHASE_STEP_BLOCKS;
            self.fit(period, offset).map(|fit| (offset, fit))
        })
    }
}

/// How likely a tempo is for dancing, 0..1: a bell over octaves around the likeliest.
fn danceable(bpm: f32) -> f32 {
    let octaves = (bpm / cfg::BPM_LIKELIEST).log2() / cfg::BPM_SPREAD_OCTAVES;
    (-0.5 * octaves * octaves).exp()
}

impl Tempo {
    pub fn new(block_rate: f32) -> Self {
        let capacity = (cfg::TEMPO_WINDOW_S * block_rate) as usize;
        let slowest = block_rate * 60.0 / cfg::BPM_MIN;
        assert!(
            capacity as f32 > slowest * cfg::TEMPO_MIN_BEATS as f32,
            "ear: a tempo window of {capacity} blocks cannot hold {} beats of {slowest}",
            cfg::TEMPO_MIN_BEATS
        );
        assert!(
            cfg::TEMPO_MIN_WINDOW_S * block_rate > slowest * cfg::TEMPO_MIN_BEATS as f32,
            "ear: the first estimate's window cannot hold {} beats of {slowest} blocks",
            cfg::TEMPO_MIN_BEATS
        );
        let steps = ((cfg::BPM_MAX - cfg::BPM_MIN) / cfg::BPM_STEP).round() as usize;
        Self {
            block_rate,
            low: VecDeque::with_capacity(capacity),
            high: VecDeque::with_capacity(capacity),
            onsets: VecDeque::with_capacity(capacity),
            capacity,
            since_estimate_s: 0.0,
            out: TempoOut::default(),
            candidates: (0..=steps).map(|i| cfg::BPM_MIN + i as f32 * cfg::BPM_STEP).collect(),
            memory: Vec::new(),
            elsewhere_s: 0.0,
            usual: None,
        }
    }

    /// Forgets what it heard, for a new track; the last tempo stays, unsure, until a new one
    /// is found.
    pub fn restart(&mut self) {
        self.low.clear();
        self.high.clear();
        self.onsets.clear();
        self.since_estimate_s = 0.0;
        self.memory.clear();
        self.elsewhere_s = 0.0;
        self.usual = None;
        self.out.confidence = 0.0;
    }

    /// Takes one block's flux and whether it is an onset, `dt` seconds long, while the ear
    /// hears music or not.
    pub fn update(&mut self, flux: Flux, onset: bool, dt: f32, music: bool) -> TempoOut {
        if music {
            if self.low.len() == self.capacity {
                self.low.pop_front();
                self.high.pop_front();
                self.onsets.pop_front();
            }
            self.low.push_back(flux.low);
            self.high.push_back(flux.high);
            self.onsets.push_back(onset);
            if let Some(usual) = self.usual.as_mut() {
                *usual += (f32::from(u8::from(onset)) - *usual) * (dt / cfg::TEMPO_USUAL_S).min(1.0);
            }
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

    /// The window, each part against its own mean; `None` if it holds no flux to go by.
    fn window(&self) -> Option<Window> {
        let all: Vec<f32> = self.low.iter().zip(&self.high).map(|(l, h)| l + h).collect();
        let all = against_mean(all.iter());
        if all.iter().all(|&v| v == 0.0) {
            return None;
        }
        Some(Window { all, low: against_mean(self.low.iter()), high: against_mean(self.high.iter()) })
    }

    /// A tempo's period, in blocks.
    fn period(&self, bpm: f32) -> f32 {
        self.block_rate * 60.0 / bpm
    }

    fn estimate(&mut self) {
        let len = self.low.len();
        if (len as f32) < cfg::TEMPO_MIN_WINDOW_S * self.block_rate {
            return;
        }
        // Onsets a block, in this window and as usual for the track; the usual starts from the
        // track's first estimate.
        let onsets = self.onsets.iter().filter(|&&onset| onset).count() as f32 / len as f32;
        let usual = *self.usual.get_or_insert(onsets);
        if onsets < cfg::TEMPO_BEATLESS_BELOW * usual {
            self.out.confidence = 0.0;
            return;
        }
        let Some(window) = self.window() else {
            self.out.confidence = 0.0;
            return;
        };

        // Each candidate's best grid over every phase, weighed by how danceable it is.
        let scores: Vec<f32> = self
            .candidates
            .iter()
            .map(|&bpm| {
                let best = window.grids(self.period(bpm)).map(|(_, fit)| fit).max_by(f32::total_cmp);
                best.map_or(0.0, |fit| fit * danceable(bpm))
            })
            .collect();
        // A fresh memory is a new track's: its tempo is taken as it is, not against the last
        // track's.
        let fresh = self.memory.is_empty();
        if fresh {
            self.memory = scores;
        } else {
            let keep = (cfg::TEMPO_INTERVAL_S / cfg::TEMPO_MEMORY_S).min(1.0);
            for (remembered, score) in self.memory.iter_mut().zip(scores) {
                *remembered += (score - *remembered) * keep;
            }
        }

        // The best remembered anywhere, and near the current tempo; a tempo far away must
        // clearly beat the current one.
        let best_where = |near: Option<f32>| {
            (0..self.candidates.len())
                .filter(|&i| near.is_none_or(|bpm| (self.candidates[i] - bpm).abs() <= cfg::TEMPO_NEAR_BPM))
                .max_by(|&a, &b| self.memory[a].total_cmp(&self.memory[b]))
                .expect("ear: there are candidate tempos")
        };
        let anywhere = best_where(None);
        let chosen = if !fresh && (self.candidates[anywhere] - self.out.bpm).abs() > cfg::TEMPO_NEAR_BPM {
            let near = best_where(Some(self.out.bpm));
            if self.memory[anywhere] > cfg::TEMPO_SWITCH * self.memory[near] { anywhere } else { near }
        } else {
            anywhere
        };

        // The peak between candidates: a parabola through the chosen and its neighbours.
        let shift = if chosen > 0 && chosen + 1 < self.candidates.len() {
            let (before, at, after) = (self.memory[chosen - 1], self.memory[chosen], self.memory[chosen + 1]);
            let curve = before - 2.0 * at + after;
            if curve < 0.0 { (0.5 * (before - after) / curve).clamp(-0.5, 0.5) } else { 0.0 }
        } else {
            0.0
        };
        self.out.bpm = self.candidates[chosen] + shift * cfg::BPM_STEP;

        // The rival: the best remembered of the tempos that are neither this one nor half or
        // double it, which would beat as well.
        let bpm = self.out.bpm;
        let related = |other: f32| [0.5, 1.0, 2.0].iter().any(|m| (other - bpm * m).abs() <= cfg::TEMPO_NEAR_BPM * m);
        let rival = (0..self.candidates.len())
            .filter(|&i| !related(self.candidates[i]))
            .map(|i| self.memory[i])
            .fold(0.0f32, f32::max);
        let beats_rival = if rival > EPS { self.memory[chosen] / rival } else { cfg::TEMPO_SURE_BEATS_RIVAL };
        self.out.confidence = ((beats_rival - 1.0) / (cfg::TEMPO_SURE_BEATS_RIVAL - 1.0)).clamp(0.0, 1.0);
        self.align(&window);
    }

    /// Pulls the beat towards the best grid at the tempo: near where the beat is, unless
    /// somewhere else has scored clearly better for a while.
    fn align(&mut self, window: &Window) {
        let period = self.period(self.out.bpm);
        // Each offset back from now at which the last beat may have been, in blocks, and how
        // well a grid there fits.
        let fits: Vec<(f32, f32)> = window.grids(period).collect();
        if fits.is_empty() {
            return;
        }
        // How far an offset is from where the beat is now, as the shorter way round the beat.
        let away = |offset: f32| (offset / period - self.out.phase + 0.5).rem_euclid(1.0) - 0.5;
        let best_of = |near: bool| {
            fits.iter()
                .filter(|(offset, _)| !near || away(*offset).abs() <= cfg::BEAT_NEAR)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .copied()
        };
        let anywhere = best_of(false).expect("ear: checked there are fits");
        let target = match best_of(true) {
            Some(near) if anywhere.1 <= cfg::BEAT_SWITCH * near.1 => {
                self.elsewhere_s = 0.0;
                near
            }
            near => {
                self.elsewhere_s += cfg::TEMPO_INTERVAL_S;
                match near {
                    Some(near) if self.elsewhere_s < cfg::BEAT_PERSIST_S => near,
                    _ => {
                        self.elsewhere_s = 0.0;
                        anywhere
                    }
                }
            }
        };
        let pull = cfg::BEAT_PULL * away(target.0);
        if pull > 0.0 {
            self.advance(pull);
        } else {
            // Back would count a beat twice; it waits at the start of the beat instead.
            self.out.phase = (self.out.phase + pull).max(0.0);
        }
    }
}

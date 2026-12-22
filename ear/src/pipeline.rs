//! Per-block feature extraction and the silence ↔ music state machine. Runs on the ear's
//! thread, once per block.

use super::dsp::{AgcRef, Biquad, EnvFollower, NoiseFloor, OnePole, OnsetDetector};
use super::sections::Sections;
use super::tempo::Tempo;
use super::AudioFeatures;
use crate::config as cfg;
use std::collections::VecDeque;
use std::time::Instant;

const EPS: f32 = 1e-6;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Silence,
    Music,
}

pub struct FeaturePipeline {
    /// Seconds per block.
    dt: f32,
    hpf: Biquad,
    // the bands tone compares
    lp_low: Biquad,
    hp_high: Biquad,
    // envelope followers (per sample)
    env_broad: EnvFollower,
    env_fast: EnvFollower, // onset detector input, not blunted by display smoothing
    env_low: EnvFollower,
    env_high: EnvFollower,
    /// The low band at the onset envelope's times: kicks, for where the beat falls. Not
    /// `env_low`, whose release holds it up through a bass line, so the next kick would
    /// barely rise above it.
    env_kick: EnvFollower,
    kick_prev: f32,
    // noise floor and AGC
    floor: NoiseFloor,
    agc: AgcRef,
    // onsets
    onsets: OnsetDetector,
    onset_count: u64,
    /// When each onset in the rate's window came, in seconds of `clock_s`.
    onset_times: VecDeque<f64>,
    // lately
    loudness_lately: OnePole,
    tone: OnePole,
    tone_now: f32,
    tempo: Tempo,
    sections: Sections,
    /// The beat count as last seen, so a beat coming round is seen; and the sections heard.
    beats_seen: u64,
    section_count: u64,
    /// Seconds of input processed, for the onset rate's window.
    clock_s: f64,
    // state machine
    state: State,
    above_s: f32,
    below_s: f32,
    music_amount: f32,
}

impl FeaturePipeline {
    /// `rate` is the input's actual sample rate.
    pub fn new(rate: f32) -> Self {
        let block_rate = rate / cfg::BLOCK_FRAMES as f32;
        Self {
            dt: 1.0 / block_rate,
            hpf: Biquad::highpass(rate, cfg::HPF_HZ, cfg::FILTER_Q),
            lp_low: Biquad::lowpass(rate, cfg::BAND_LOW_MAX_HZ, cfg::FILTER_Q),
            hp_high: Biquad::highpass(rate, cfg::BAND_HIGH_MIN_HZ, cfg::FILTER_Q),
            env_broad: EnvFollower::new(cfg::ENV_ATTACK_S, cfg::ENV_RELEASE_S, rate),
            env_fast: EnvFollower::new(cfg::ONSET_ENV_ATTACK_S, cfg::ONSET_ENV_RELEASE_S, rate),
            env_low: EnvFollower::new(cfg::ENV_ATTACK_S, cfg::ENV_RELEASE_S, rate),
            env_high: EnvFollower::new(cfg::ENV_ATTACK_S, cfg::ENV_RELEASE_S, rate),
            env_kick: EnvFollower::new(cfg::ONSET_ENV_ATTACK_S, cfg::ONSET_ENV_RELEASE_S, rate),
            kick_prev: 0.0,
            floor: NoiseFloor::new(cfg::FLOOR_WINDOW_S, cfg::FLOOR_SUBWINDOWS, block_rate),
            agc: AgcRef::new(cfg::AGC_RISE_S, cfg::AGC_FALL_S, block_rate, cfg::AGC_MIN_REF),
            onsets: OnsetDetector::new(
                cfg::ONSET_STATS_S,
                cfg::ONSET_K,
                cfg::ONSET_MIN_STRENGTH,
                cfg::ONSET_REFRACTORY_S,
                block_rate,
            ),
            onset_count: 0,
            onset_times: VecDeque::new(),
            loudness_lately: OnePole::new(cfg::LOUDNESS_LATELY_S, block_rate),
            tone: OnePole::new(cfg::TONE_S, block_rate),
            tone_now: 0.0,
            tempo: Tempo::new(block_rate),
            sections: Sections::new(),
            beats_seen: 0,
            section_count: 0,
            clock_s: 0.0,
            state: State::Silence,
            above_s: 0.0,
            below_s: 0.0,
            music_amount: 0.0,
        }
    }

    /// Process one block of `BLOCK_FRAMES` mono samples, full scale ±1, and return the fresh
    /// AudioFeatures to publish.
    pub fn process_block(&mut self, mono: &[f32]) -> AudioFeatures {
        assert_eq!(mono.len(), cfg::BLOCK_FRAMES, "ear: a block of the wrong size");
        let dt = self.dt;
        self.clock_s += f64::from(dt);

        // per-sample filter and envelope chain
        for &sample in mono {
            let x = self.hpf.process(sample);
            self.env_broad.process(x);
            self.env_fast.process(x);
            let low = self.lp_low.process(x);
            self.env_low.process(low);
            self.env_kick.process(low);
            self.env_high.process(self.hp_high.process(x));
        }
        let eb = self.env_broad.value();
        let ef = self.env_fast.value();
        let (el, eh) = (self.env_low.value(), self.env_high.value());

        // noise floor (frozen in MUSIC) and AGC (frozen outside MUSIC)
        let music = self.state == State::Music;
        self.floor.update(eb, music);
        let effective_floor = self.floor.floor() * cfg::FLOOR_MARGIN;
        self.agc.update(eb, !music);
        let agc_ref = self.agc.reference();

        // Until the AGC has heard music, its reference can sit at or under the floor; the span
        // is then at least the floor itself, or anything above the floor would read as a peak.
        let span = (agc_ref - effective_floor).max(effective_floor).max(EPS);
        let energy = ((eb - effective_floor).max(0.0) / span).min(cfg::NORM_HEADROOM);

        // onsets: rectified derivative of the fast envelope, adaptive threshold
        let (onset_strength, onset) = self.onsets.process(ef, agc_ref, dt);
        if onset {
            self.onset_count += 1;
            self.onset_times.push_back(self.clock_s);
        }
        let since = self.clock_s - f64::from(cfg::ONSET_RATE_WINDOW_S);
        while self.onset_times.front().is_some_and(|&at| at < since) {
            self.onset_times.pop_front();
        }
        let onset_rate = self.onset_times.len() as f32 / cfg::ONSET_RATE_WINDOW_S;

        let loudness_lately = self.loudness_lately.process(energy.min(1.0));
        // Tone only moves while there is music, so silence does not wash it out.
        if music && el + eh > EPS {
            self.tone_now = self.tone.process((eh - el) / (eh + el));
        }

        // state machine with hysteresis and hold times
        match self.state {
            State::Silence => {
                self.above_s = if energy > cfg::UP_THRESHOLD {
                    self.above_s + dt
                } else {
                    0.0
                };
                if self.above_s > cfg::UP_HOLD_S {
                    self.state = State::Music;
                    self.below_s = 0.0;
                    // Music after silence is taken to be a new track.
                    self.tempo.restart();
                    self.sections.restart();
                    eprintln!("ear: state SILENCE → MUSIC");
                }
            }
            State::Music => {
                self.below_s = if energy < cfg::DOWN_THRESHOLD {
                    self.below_s + dt
                } else {
                    0.0
                };
                if self.below_s > cfg::DOWN_HOLD_S {
                    self.state = State::Silence;
                    self.above_s = 0.0;
                    eprintln!("ear: state MUSIC → SILENCE");
                }
            }
        }
        let target = if self.state == State::Music { 1.0 } else { 0.0 };
        let slew = if target > self.music_amount {
            dt / cfg::FADE_UP_S
        } else {
            dt / cfg::FADE_DOWN_S
        };
        self.music_amount += (target - self.music_amount).clamp(-slew, slew);

        // A kick's strength the way an onset's is: the low band's rise, against the AGC's level.
        let kick_env = self.env_kick.value();
        let kick_strength = ((kick_env - self.kick_prev).max(0.0) / agc_ref).min(4.0);
        self.kick_prev = kick_env;
        let tempo = self.tempo.update(onset_strength, kick_strength, onset, dt, self.state == State::Music);
        // Sections are heard beat by beat while the ear hears music and has a tempo, sure or
        // not: in a breakdown it is held, unsure, and the breakdown is a section too.
        if self.state == State::Music && tempo.bpm > 0.0 {
            let brightness = if el + eh > EPS { (eh - el) / (eh + el) } else { 0.0 };
            self.sections.hear(energy, onset_strength, brightness);
            if tempo.beats > self.beats_seen {
                self.section_count = self.sections.beat();
            }
        }
        self.beats_seen = tempo.beats;

        AudioFeatures {
            at: Instant::now(),
            energy,
            loudness_lately,
            onset_rate,
            tone: self.tone_now,
            bpm: tempo.bpm,
            tempo_confidence: tempo.confidence,
            beat_phase: tempo.phase,
            beat_count: tempo.beats,
            section_count: self.section_count,
            onset_count: self.onset_count,
            music_amount: self.music_amount,
            music: self.state == State::Music,
            noise_floor: effective_floor,
            agc_ref,
        }
    }
}

//! Per-block feature extraction and the silence ↔ music state machine. Runs on the ear's
//! thread, once per block.

use super::dsp::{AgcRef, Biquad, EnvFollower, NoiseFloor, OnsetDetector};
use super::AudioFeatures;
use crate::config as cfg;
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
    // envelope followers (per sample)
    env_broad: EnvFollower,
    env_fast: EnvFollower, // onset detector input, not blunted by display smoothing
    // noise floor and AGC
    floor: NoiseFloor,
    agc: AgcRef,
    // onsets
    onsets: OnsetDetector,
    onset_count: u64,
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
            env_broad: EnvFollower::new(cfg::ENV_ATTACK_S, cfg::ENV_RELEASE_S, rate),
            env_fast: EnvFollower::new(cfg::ONSET_ENV_ATTACK_S, cfg::ONSET_ENV_RELEASE_S, rate),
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

        // per-sample filter and envelope chain
        for &sample in mono {
            let x = self.hpf.process(sample);
            self.env_broad.process(x);
            self.env_fast.process(x);
        }
        let eb = self.env_broad.value();
        let ef = self.env_fast.value();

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
        if self.onsets.process(ef, agc_ref, dt) {
            self.onset_count += 1;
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

        AudioFeatures {
            at: Instant::now(),
            energy,
            onset_count: self.onset_count,
            music_amount: self.music_amount,
            music: self.state == State::Music,
            noise_floor: effective_floor,
            agc_ref,
        }
    }
}

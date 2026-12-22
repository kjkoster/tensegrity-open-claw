//! The ear's tuning. Values from the cabinet's ear on `last-version-with-ear`, where it listened
//! through a USB interface; a microphone in a room will want some of them tuned again.

use std::time::Duration;

// ── Capture ──────────────────────────────────────────────────────────────────
/// Samples per block the pipeline works on, after mixing to mono: ≈10.7 ms at 48 kHz. The
/// input's own buffers come in whatever size the system picks and are cut to this.
pub const BLOCK_FRAMES: usize = 512;
/// Blocks the capture may get ahead of the pipeline before it drops one.
pub const QUEUED_BUFFERS: usize = 64;
/// Longest wait between reopen attempts.
pub const DEVICE_RETRY_MAX_S: u64 = 30;
/// An input that delivers nothing for this long has stalled, and is reopened.
pub const STALL: Duration = Duration::from_secs(1);
/// An input that delivers only exact zeros for this long is not listening: on macOS, that is
/// what a program without microphone permission gets. Said loudly, once per stretch.
pub const DIGITAL_SILENCE_S: f32 = 5.0;

// ── High-pass filter ─────────────────────────────────────────────────────────
pub const HPF_HZ: f32 = 90.0;
pub const FILTER_Q: f32 = 0.707;

// ── Envelope followers ───────────────────────────────────────────────────────
pub const ENV_ATTACK_S: f32 = 0.010; // ≤ 15 ms keeps lights tight on hits
pub const ENV_RELEASE_S: f32 = 0.200;
pub const ONSET_ENV_ATTACK_S: f32 = 0.001;
pub const ONSET_ENV_RELEASE_S: f32 = 0.050;

// ── Noise-floor tracking ─────────────────────────────────────────────────────
pub const FLOOR_WINDOW_S: f32 = 8.0;
pub const FLOOR_SUBWINDOWS: usize = 16;
pub const FLOOR_MARGIN: f32 = 1.75;

// ── AGC ──────────────────────────────────────────────────────────────────────
pub const AGC_RISE_S: f32 = 1.0;
pub const AGC_FALL_S: f32 = 30.0; // must stay slow or the AGC becomes a compressor
pub const AGC_MIN_REF: f32 = 1e-3;
pub const NORM_HEADROOM: f32 = 1.5; // genuine peaks may read > 1.0

// ── Onsets ───────────────────────────────────────────────────────────────────
pub const ONSET_STATS_S: f32 = 1.5; // history window for the adaptive threshold
pub const ONSET_K: f32 = 2.0; // fire above mean + k·std
pub const ONSET_MIN_STRENGTH: f32 = 0.02; // absolute veto against digital silence
pub const ONSET_REFRACTORY_S: f32 = 0.09;

// ── Published features ───────────────────────────────────────────────────────
/// Older snapshots are stale: what the ear heard then is no longer what the room sounds like.
pub const STALE: Duration = Duration::from_millis(250);
pub const STATUS_INTERVAL_S: f32 = 5.0;

// ── Silence ↔ music state machine ────────────────────────────────────────────
pub const UP_THRESHOLD: f32 = 0.15;
pub const DOWN_THRESHOLD: f32 = 0.05; // must be < UP_THRESHOLD
pub const UP_HOLD_S: f32 = 0.5;
pub const DOWN_HOLD_S: f32 = 6.0; // a quiet bridge must not flip the state
pub const FADE_UP_S: f32 = 1.5;
pub const FADE_DOWN_S: f32 = 3.0;

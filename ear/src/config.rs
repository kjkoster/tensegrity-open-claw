//! The ear's tuning. Values from the cabinet's ear on `last-version-with-ear`, where it listened
//! through a USB interface; a microphone in a room will want some of them tuned again.

use std::time::Duration;

// ── Capture ──────────────────────────────────────────────────────────────────
/// Samples per block the pipeline works on, after mixing to mono: ≈10.7 ms at 48 kHz. The
/// input's own buffers come in whatever size the system picks and are cut to this.
pub const BLOCK_FRAMES: usize = 512;
/// Blocks the capture may get ahead of the pipeline before it drops one.
pub const QUEUED_BUFFERS: usize = 64;
/// Samples each of those buffers is allocated to hold, after mixing to mono: more than the
/// system's buffers bring. A bigger one grows its buffer, once.
pub const QUEUED_BUFFER_FRAMES: usize = 8192;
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
/// The most the floor is taken to be, as the broadband envelope, full scale being 1. Above it
/// is no room's noise but loud music heard from the start, with no quiet in it to learn the
/// floor from, which against a floor of its own level never reads as music.
pub const FLOOR_MAX: f32 = 0.02;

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

// ── Tone ─────────────────────────────────────────────────────────────────────
/// The low band runs up to here, the high band from the second; tone compares their loudness.
pub const BAND_LOW_MAX_HZ: f32 = 250.0;
pub const BAND_HIGH_MIN_HZ: f32 = 4_000.0;
/// Tone is a slow average, so one cymbal or one bass note does not swing it.
pub const TONE_S: f32 = 8.0;

// ── Lately ───────────────────────────────────────────────────────────────────
pub const LOUDNESS_LATELY_S: f32 = 5.0;
/// Onsets are counted over this window for their rate.
pub const ONSET_RATE_WINDOW_S: f32 = 6.0;

// ── Flux ─────────────────────────────────────────────────────────────────────
/// The filterbank's band edges: octaves from below the kick to above the hi-hats. The bands
/// up to the second are the flux's low part, the kicks'; the rest its high part.
pub const FLUX_EDGES_HZ: [f32; 9] = [30.0, 60.0, 120.0, 240.0, 480.0, 960.0, 1_920.0, 3_840.0, 7_680.0];
pub const FLUX_LOW_MAX_HZ: f32 = 120.0;
/// A band's loudness counts as ln(1 + this × its RMS): near its logarithm for anything above
/// a whisper, full scale being 1.
pub const FLUX_COMPRESSION: f32 = 1_000.0;

// ── Tempo ────────────────────────────────────────────────────────────────────
/// The flux over this long is tried against every candidate tempo: a few bars.
pub const TEMPO_WINDOW_S: f32 = 8.0;
/// No estimate until this much of it is heard, and no grid of fewer beats is tried.
pub const TEMPO_MIN_WINDOW_S: f32 = 5.0;
pub const TEMPO_MIN_BEATS: usize = 4;
pub const TEMPO_INTERVAL_S: f32 = 0.25;
/// The candidate tempos, in steps of this, and the phases each is tried at, in steps of this
/// part of a block.
pub const BPM_MIN: f32 = 60.0;
pub const BPM_MAX: f32 = 180.0;
pub const BPM_STEP: f32 = 0.5;
pub const TEMPO_PHASE_STEP_BLOCKS: f32 = 0.5;
/// How much the low and high parts taking turns on the beats counts, against the flux on them.
pub const BACKBEAT_WEIGHT: f32 = 0.5;
/// How likely a tempo is for dancing: a bell over octaves, peaking here, this many octaves wide.
pub const BPM_LIKELIEST: f32 = 120.0;
pub const BPM_SPREAD_OCTAVES: f32 = 0.5;
/// How long the memory of which tempos fitted lasts.
pub const TEMPO_MEMORY_S: f32 = 6.0;
/// A tempo further than this from the current one replaces it only if it is remembered as
/// fitting this many times better.
pub const TEMPO_NEAR_BPM: f32 = 3.0;
pub const TEMPO_SWITCH: f32 = 1.2;
/// The ear is sure of a tempo that is remembered this many times better than its rival, the
/// best of the tempos that are neither it nor half or double it, and the less sure the closer
/// the rival comes.
pub const TEMPO_SURE_BEATS_RIVAL: f32 = 2.0;
/// How long somewhere away from the beat must score clearly better before the beat moves there.
pub const BEAT_PERSIST_S: f32 = 2.0;
/// A window with fewer onsets than this part of the track's usual has no beat to go by: a
/// breakdown suggests all sorts of tempos, and the beat that comes back after it is usually
/// the one before. The tempo is held, unsure, until the onsets come back. Counted, not
/// weighed: a held chord ripples the onset strength without ever making an onset. The usual
/// is an average over the time after.
pub const TEMPO_BEATLESS_BELOW: f32 = 0.5;
pub const TEMPO_USUAL_S: f32 = 30.0;
/// How much of the measured error in where the beat falls each estimate corrects: a beat is
/// pulled into line over a few estimates, not jumped.
pub const BEAT_PULL: f32 = 0.5;
/// The beat is lined up with the best grid near where it already is, within this much of a
/// beat either way; it moves to somewhere else only once that scores this many times better
/// for `BEAT_PERSIST_S`.
pub const BEAT_NEAR: f32 = 0.15;
pub const BEAT_SWITCH: f32 = 1.5;

// ── Sections ─────────────────────────────────────────────────────────────────
/// A new section, a drop or a breakdown, is heard as the last few beats sounding unlike the
/// ones before them: louder or quieter, punchier or softer, brighter or darker, by this much
/// together. Loudness and punch count by their logarithm, so a doubling is a step of ln 2.
pub const SECTION_RECENT_BEATS: usize = 2;
pub const SECTION_BEFORE_BEATS: usize = 8;
pub const SECTION_CHANGE: f32 = 0.6;
/// No two sections closer than this, in beats: one change is heard once.
pub const SECTION_MIN_BEATS: u64 = 8;
/// Nor in a track's first beats, while the loudness reference is still finding its level.
pub const SECTION_SETTLING_BEATS: u64 = 16;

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

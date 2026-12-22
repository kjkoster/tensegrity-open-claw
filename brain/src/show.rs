//! The show: the Director, which chooses the show state every frame, and what each state asks
//! of the fixtures.
//!
//! Test mode first, then the calendar. Outside a show the state is `blackout`, inside one it
//! is `run`; in both, both lamps are dark. Wrist, which `run` drove and whose phases the lamps
//! showed, is on `last-version-with-wrist`.
//!
//! The chord enters test mode, `test_blackout`, whatever the calendar says, and leaves it, back
//! to what the calendar says. Test mode ends itself after `TEST_MODE_TIMEOUT` without a chord,
//! because a rig left in it would ignore the calendar unattended.
//!
//! In test mode the left lamp flashes, `TEST_FLASH_FRAMES` lit of every `TEST_FLASH_PERIOD`,
//! and the right lamp is dark.
//!
//! The show state, test mode included, is the brain's own: handed to its OSC as `/brain/show`
//! on every change, and logged with what caused it.

use crate::face::FaceState;
use crate::face_show;
use cortex::calendar::{self, Calendar};
use cortex::latest::{LatestRx, LatestTx, latest};
use std::time::{Duration, Instant};

/// The left lamp's flash in test mode: lit for this many frames...
const TEST_FLASH_FRAMES: u32 = 2;
/// ...of every this many.
const TEST_FLASH_PERIOD: u32 = 80;
/// The flash's level, 0..1.
const TEST_FLASH_LEVEL: f64 = 0.75;
/// How long test mode lasts without a chord.
const TEST_MODE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The show state is `/brain/show`'s, generated from `fixtures/brain.oscquery.json`, so the
/// states and the words they are logged and reported by are the file's.
pub use crate::osc::brain::BrainShow as State;

pub struct Show {
    /// The state, for the brain's OSC.
    states: LatestTx<State>,
    calendar: &'static Calendar,
    /// The face's chord count as last read; the face counts from zero, and so does this.
    seen_chords: u32,
    /// When test mode last began. Whether it is on is the state's to say.
    test_since: Instant,
    state: State,
    /// Frames already played in the current state.
    frames: u32,
}

impl Show {
    /// The show, and the reader of its state.
    pub fn new(calendar: &'static Calendar) -> (Self, LatestRx<State>) {
        let state = State::Blackout;
        eprintln!("show: {}", state.word());
        let (states, state_reader) = latest(state);
        let show = Self {
            states,
            calendar,
            seen_chords: 0,
            test_since: Instant::now(),
            state,
            frames: 0,
        };
        (show, state_reader)
    }

    /// Fills this frame's slots, given what the door says.
    pub fn fill(&mut self, slots: &mut [u8], face: &FaceState) {
        // A chord takes seconds to make, so one frame never sees two.
        let chorded = face.chords != self.seen_chords;
        self.seen_chords = face.chords;

        let timed_out = is_test(self.state) && self.test_since.elapsed() >= TEST_MODE_TIMEOUT;

        if let Some((next, why)) = self.next(chorded, timed_out) {
            self.enter(next, why);
        }

        let left = self.left_lamp();
        self.frames = self.frames.saturating_add(1);
        face_show::fill(slots, left, 0.0);
    }

    /// The state this frame moves to, if it moves, and why: the chord into and out of test
    /// mode, its timeout, and the calendar.
    fn next(&self, chorded: bool, timed_out: bool) -> Option<(State, &'static str)> {
        let on = self.calendar.plays(calendar::now());
        match self.state {
            State::Blackout | State::Run if chorded => {
                Some((State::TestBlackout, "chord, test mode"))
            }
            State::TestBlackout if chorded || timed_out => {
                Some(match (timed_out, on) {
                    (false, true) => (State::Run, "chord, test mode off, in a show"),
                    (false, false) => (State::Blackout, "chord, test mode off, outside a show"),
                    (true, true) => (State::Run, "test mode timed out, in a show"),
                    (true, false) => (State::Blackout, "test mode timed out, outside a show"),
                })
            }
            State::Run if !on => Some((State::Blackout, "outside a show")),
            State::Blackout if on => Some((State::Run, "a show has begun")),
            _ => None,
        }
    }

    fn enter(&mut self, next: State, why: &str) {
        eprintln!("show: {} → {} — {why}", self.state.word(), next.word());
        if is_test(next) && !is_test(self.state) {
            self.test_since = Instant::now();
        }
        self.states.publish(next);
        self.state = next;
        self.frames = 0;
    }

    /// The left lamp's level this frame, 0..1. The test flash counts from the state's first
    /// frame, so test mode starts lit.
    fn left_lamp(&self) -> f64 {
        match self.state {
            State::TestBlackout if self.frames % TEST_FLASH_PERIOD < TEST_FLASH_FRAMES => {
                TEST_FLASH_LEVEL
            }
            _ => 0.0,
        }
    }
}

/// Whether `state` is test mode's.
fn is_test(state: State) -> bool {
    matches!(state, State::TestBlackout)
}

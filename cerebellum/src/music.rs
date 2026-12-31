//! The automatic show: what the music asks of the heads while the children leave the pad
//! alone. It counts beats, bars and phrases at the music's tempo, reads the music's mood, and
//! from those picks how the heads move, and their colour and gobo. What `SHOW.md` gives as the
//! automatic show, this is.
//!
//! It runs all the time, so it is counting along when the children put the pad down; the look
//! only listens to it while the pad is idle.

use crate::patch::Capability;
use crate::patch::uking_zq02015::{PATCHED as HEADS, color, gobo};
use ear::AudioFeatures;
use std::f64::consts::TAU;
use std::time::{SystemTime, UNIX_EPOCH};

/// Counting: beats to a bar, bars to a phrase.
const BEATS_PER_BAR: u64 = 4;
const BARS_PER_PHRASE: u64 = 8;
const BEATS_PER_PHRASE: u64 = BEATS_PER_BAR * BARS_PER_PHRASE;
/// The ear's tempo is followed from this sure up; below it, the show counts on at the last
/// tempo it was sure of, or this one if it never was.
const TEMPO_TRUSTED_FROM: f32 = 0.3;
const UNSURE_BPM: f64 = 90.0;
/// How much of the difference between the show's beat and the ear's each frame takes up: the
/// show's count follows the ear's without jumping.
const BEAT_LOCK: f64 = 0.05;

/// Drive, 0..1, from loudness lately, the onset rate against what reads as busy, and the
/// tempo between a slow and a fast one; the weights add up to 1.
const DRIVE_LOUDNESS: f64 = 0.5;
const DRIVE_ONSETS: f64 = 0.3;
const DRIVE_TEMPO: f64 = 0.2;
const BUSY_ONSETS_PER_S: f64 = 6.0;
const SLOW_BPM: f64 = 80.0;
const FAST_BPM: f64 = 150.0;
/// Where drive moves the mood up into groove and dance, and back down: apart, so the mood does
/// not flicker at the edges.
const GROOVE_FROM: f64 = 0.35;
const GROOVE_UNTIL: f64 = 0.25;
const DANCE_FROM: f64 = 0.6;
const DANCE_UNTIL: f64 = 0.5;
/// The least time in a mood before it may change.
const MOOD_HOLD_S: f64 = 20.0;
/// Silence longer than this lets the mood settle to calm.
const LONG_SILENCE_S: f64 = 30.0;
/// Tone is dark or bright against its own average over this long, not against a fixed
/// value: a microphone, and the room, colour it.
const TONE_AVERAGE_S: f64 = 120.0;

/// How far from straight out the figures take the spot, as the look's spots count it.
const FIGURE_REACH: f64 = 0.6;
/// How far a calm head wanders either side of the middle, as a fraction of its travel.
const CALM_PAN_REACH: f64 = 0.25;
const CALM_TILT_REACH: f64 = 0.25;
/// A calm head is given somewhere new every this many beats, and glides there all that time;
/// the heads take their turns, so they do not all set off at once.
const CALM_BEATS: u64 = 2 * BEATS_PER_BAR;
/// A dance step is to land within this much of a beat, and hold for the rest; a groove move
/// within this much, so the heads rest a moment on each beat and the beat shows.
const DANCE_STEP_BEATS: f64 = 0.25;
const GROOVE_ARRIVE_BEATS: f64 = 0.6;
/// Above this tempo, dance steps only on beats 1 and 3: quicker would blur, and wear the
/// motors.
const HALF_TIME_FROM_BPM: f64 = 135.0;
/// How long before a beat the heads set off for it: what the ear, the widget and the motors
/// take between a beat in the room and a head moving to it. A guess, not a measurement:
/// film the heads with the music and set it so the moves land on the beat.
const LEAD_S: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    Calm,
    Groove,
    Dance,
}

/// How the heads move together: as in the children's control.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pairing {
    Alike,
    Mirrored,
    Opposite,
}

/// The shapes a groove traces, one round per cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Figure {
    Circle,
    Eight,
    Sweep,
}

/// Where each head is to go next. A target holds until the next beat it changes on; the head's
/// motors take it there, at the speed `Asked::travel_s` calls for, not the frames.
#[derive(Clone, Copy, Debug)]
pub enum Movement {
    /// Each head's aim, as fractions of its pan and tilt travel.
    Aims([(f64, f64); HEADS.len()]),
    /// Each head's spot, as the look counts spots.
    Spots([(f64, f64); HEADS.len()]),
}

/// What the music asks of each head this frame.
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    pub movement: Movement,
    /// How long a head should take to reach a new target, in seconds.
    pub travel_s: f64,
    pub colours: [Capability; HEADS.len()],
    pub gobos: [Capability; HEADS.len()],
    /// The phrase being played, counted from the start; the look takes over on a new one.
    pub phrase: u64,
}

pub struct Music {
    /// Beats counted since the start, and the tempo they are counted at.
    beats: f64,
    bpm: f64,
    mood: Mood,
    mood_for_s: f64,
    silence_s: f64,
    tone_average: Option<f64>,
    /// Whether the music sounds bright now, and as the colours have it: they change on a
    /// phrase, not when the tone crosses its average.
    bright_now: bool,
    bright: bool,
    pairing: Pairing,
    figure: Figure,
    /// Steps through the mood's colours and gobos.
    colour: usize,
    gobo: usize,
    /// Where each head wanders to in calm.
    calm: [(f64, f64); HEADS.len()],
    /// The phrases played, the beat in the current one, and the last beat counted.
    phrase: u64,
    in_phrase: u64,
    beat: u64,
    /// The ear's section counter as last seen.
    sections_seen: u64,
    /// The state of a xorshift generator.
    random: u64,
}

impl Music {
    pub fn new() -> Self {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("music: the clock is before 1970");
        Self {
            beats: 0.0,
            bpm: UNSURE_BPM,
            mood: Mood::Calm,
            mood_for_s: 0.0,
            silence_s: 0.0,
            tone_average: None,
            bright_now: false,
            bright: false,
            pairing: Pairing::Alike,
            figure: Figure::Circle,
            colour: 0,
            gobo: 0,
            calm: [(0.5, 0.5); HEADS.len()],
            phrase: 0,
            in_phrase: 0,
            beat: 0,
            sections_seen: 0,
            // Xorshift never leaves zero, so the seed may not be it.
            random: (since_epoch.as_nanos() as u64).rotate_left(17) | 1,
        }
    }

    /// Moves on by `dt` seconds, given what the ear heard last if that is fresh.
    pub fn step(&mut self, dt: f64, heard: Option<AudioFeatures>) -> Asked {
        assert!(dt.is_finite() && dt >= 0.0, "music: {dt} seconds since the last frame");
        let music = heard.is_some_and(|features| features.music);

        // The count: at the ear's tempo while it is sure, and lined up with its beat. The ear's
        // phase is as of its snapshot, so it is brought on to now before the two are compared.
        let sure = heard.filter(|f| f.tempo_confidence >= TEMPO_TRUSTED_FROM && f.bpm > 0.0);
        if let Some(features) = sure {
            self.bpm = f64::from(features.bpm);
        }
        self.beats += dt * self.bpm / 60.0;
        if let Some(features) = sure {
            let phase = f64::from(features.beat_phase) + features.at.elapsed().as_secs_f64() * self.bpm / 60.0;
            let error = (phase - self.beats.fract() + 0.5).rem_euclid(1.0) - 0.5;
            self.beats = (self.beats + BEAT_LOCK * error).max(self.beats.floor());
        }

        self.mood_for_s += dt;
        self.silence_s = if music { 0.0 } else { self.silence_s + dt };
        if let Some(features) = heard.filter(|f| f.music) {
            self.hear_tone(dt, f64::from(features.tone));
        }

        // A new section the ear heard starts a phrase where it started, a couple of beats ago:
        // the show's bars line up with the music's from then on. The ear's counter starts
        // again when its input is reopened.
        if let Some(features) = heard {
            if features.section_count < self.sections_seen {
                self.sections_seen = features.section_count;
            } else if features.section_count > self.sections_seen {
                self.sections_seen = features.section_count;
                eprintln!("music: a new section, a new phrase");
                // The ear hears a section on a beat, just gone. Where the show's count is still
                // short of that beat, in the later half of its own, the count below takes it.
                let beat_to_come = u64::from(self.beats.fract() >= 0.5);
                self.in_phrase = ear::SECTION_HEARD_AFTER_BEATS - beat_to_come;
                self.phrase += 1;
                self.new_phrase(heard);
            }
        }

        let beat = self.beats.floor() as u64;
        while self.beat < beat {
            self.beat += 1;
            self.in_phrase += 1;
            if self.in_phrase >= BEATS_PER_PHRASE {
                self.in_phrase = 0;
                self.phrase += 1;
                self.new_phrase(heard);
            }
            // Never on the same beat as a colour change, which comes on the first.
            if self.in_phrase == 2 && self.phrase % self.phrases_per_gobo() == 0 {
                self.gobo += 1;
            }
            // Each calm head on its own turn, two beats after the one before.
            for i in 0..HEADS.len() {
                if self.beat % CALM_BEATS == (2 * i as u64) % CALM_BEATS {
                    self.calm[i] = (
                        0.5 + CALM_PAN_REACH * (2.0 * self.unit() - 1.0),
                        0.5 + CALM_TILT_REACH * (2.0 * self.unit() - 1.0),
                    );
                }
            }
        }
        self.asked()
    }

    /// Takes in the ear's tone, and whether it is bright against its own average.
    fn hear_tone(&mut self, dt: f64, tone: f64) {
        let average = self.tone_average.get_or_insert(tone);
        let pull = (dt / TONE_AVERAGE_S).min(1.0);
        *average += (tone - *average) * pull;
        self.bright_now = tone > *average;
    }

    /// The mood drive calls for, from the current one: each edge has its way up and its way down.
    fn mood_called_for(&self, heard: Option<AudioFeatures>) -> Mood {
        let Some(features) = heard.filter(|f| f.music) else {
            return if self.silence_s > LONG_SILENCE_S { Mood::Calm } else { self.mood };
        };
        let loudness = f64::from(features.loudness_lately).clamp(0.0, 1.0);
        let onsets = (f64::from(features.onset_rate) / BUSY_ONSETS_PER_S).clamp(0.0, 1.0);
        let tempo = if features.tempo_confidence >= TEMPO_TRUSTED_FROM {
            ((f64::from(features.bpm) - SLOW_BPM) / (FAST_BPM - SLOW_BPM)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let drive = DRIVE_LOUDNESS * loudness + DRIVE_ONSETS * onsets + DRIVE_TEMPO * tempo;
        match self.mood {
            Mood::Calm if drive >= DANCE_FROM => Mood::Dance,
            Mood::Calm if drive >= GROOVE_FROM => Mood::Groove,
            Mood::Groove if drive >= DANCE_FROM => Mood::Dance,
            Mood::Groove if drive < GROOVE_UNTIL => Mood::Calm,
            Mood::Dance if drive < GROOVE_UNTIL => Mood::Calm,
            Mood::Dance if drive < DANCE_UNTIL => Mood::Groove,
            unchanged => unchanged,
        }
    }

    /// The first beat of a phrase: where the mood may change, and the larger changes land.
    fn new_phrase(&mut self, heard: Option<AudioFeatures>) {
        let called_for = self.mood_called_for(heard);
        if called_for != self.mood && self.mood_for_s >= MOOD_HOLD_S {
            eprintln!("music: {:?} → {called_for:?} at {:.1} BPM", self.mood, self.bpm);
            self.mood = called_for;
            self.mood_for_s = 0.0;
        }
        self.bright = self.bright_now;
        let phrases_per_colour = if self.mood == Mood::Calm { 4 } else { 1 };
        if self.phrase % phrases_per_colour == 0 {
            self.colour += 1;
        }
        match self.mood {
            Mood::Calm => self.pairing = Pairing::Alike,
            Mood::Groove => {
                if self.phrase % 2 == 0 {
                    self.figure = [Figure::Circle, Figure::Eight, Figure::Sweep][self.pick(3)];
                    self.pairing = [Pairing::Alike, Pairing::Mirrored][self.pick(2)];
                }
            }
            Mood::Dance => self.pairing = [Pairing::Mirrored, Pairing::Opposite][self.pick(2)],
        }
    }

    fn phrases_per_gobo(&self) -> u64 {
        if self.mood == Mood::Calm { 4 } else { 2 }
    }

    fn asked(&self) -> Asked {
        let (colours, gobos) = self.palette();
        let colour = colours[self.colour % colours.len()];
        // Heads in pairs wear a colour well apart: halfway round the set.
        let partner = colours[(self.colour + colours.len() / 2) % colours.len()];
        let gobo = gobos[self.gobo % gobos.len()];
        let split = self.pairing != Pairing::Alike;
        let beat_s = 60.0 / self.bpm;
        let travel_s = match self.mood {
            Mood::Calm => CALM_BEATS as f64 * beat_s,
            Mood::Groove => GROOVE_ARRIVE_BEATS * beat_s,
            Mood::Dance => DANCE_STEP_BEATS * beat_s,
        };
        let mut asked = Asked {
            movement: self.movement(),
            travel_s,
            colours: [colour; HEADS.len()],
            gobos: [gobo; HEADS.len()],
            phrase: self.phrase,
        };
        for (i, head_colour) in asked.colours.iter_mut().enumerate() {
            if split && pairs(i) {
                *head_colour = partner;
            }
        }
        asked
    }

    /// The mood's colours, by tone, and its gobos: open and the still ones only.
    fn palette(&self) -> (&'static [Capability], &'static [Capability]) {
        use color::{BLUE, GREEN, LIGHT_BLUE, ORANGE, PINK, RED, WHITE, YELLOW};
        match (self.mood, self.bright) {
            (Mood::Calm, false) => (&[BLUE, LIGHT_BLUE], &[gobo::OPEN, gobo::CIRCLE, gobo::ROSE]),
            (Mood::Calm, true) => (&[PINK, ORANGE, WHITE], &[gobo::OPEN, gobo::CIRCLE, gobo::ROSE]),
            (Mood::Groove, false) => (&[BLUE, GREEN, PINK, ORANGE], &[gobo::PETALS, gobo::STAR_FLOWER, gobo::TWISTER]),
            (Mood::Groove, true) => (&[LIGHT_BLUE, YELLOW, GREEN, PINK], &[gobo::PETALS, gobo::STAR_FLOWER, gobo::TWISTER]),
            (Mood::Dance, false) => (&[RED, BLUE, GREEN, ORANGE], &[gobo::DOTS, gobo::TRIANGLES, gobo::VIRUS]),
            (Mood::Dance, true) => (&[YELLOW, LIGHT_BLUE, PINK, WHITE], &[gobo::DOTS, gobo::TRIANGLES, gobo::VIRUS]),
        }
    }

    /// Where each head is to go next.
    fn movement(&self) -> Movement {
        // The beat in the phrase the heads go for: the coming one once it is within the lead,
        // so they set off early enough to land on it.
        let lead = LEAD_S * self.bpm / 60.0;
        let early = (self.beats.fract() + lead).floor() as u64;
        let beat = (self.in_phrase + early) % BEATS_PER_PHRASE;
        let (x, y) = match self.mood {
            Mood::Calm => return Movement::Aims(self.calm),
            Mood::Groove => {
                // A circle or an eight takes a phrase, a sweep half of one. The target is where
                // the figure will be at the next beat, reached early in the beat.
                let cycle = if self.figure == Figure::Sweep { BEATS_PER_PHRASE / 2 } else { BEATS_PER_PHRASE };
                let turn = TAU * ((beat + 1) % cycle) as f64 / cycle as f64;
                match self.figure {
                    Figure::Circle => (turn.cos(), turn.sin()),
                    Figure::Eight => (turn.sin(), (2.0 * turn).sin() / 2.0),
                    Figure::Sweep => (turn.sin(), 0.3),
                }
            }
            Mood::Dance => {
                // Back and forth between two corners within the bar, and across the square into
                // its first beat, so the downbeat is the big move; above a tempo, on beats 1 and
                // 3 only.
                let (bar, in_bar) = (beat / BEATS_PER_BAR, (beat % BEATS_PER_BAR) as usize);
                let step = if self.bpm > HALF_TIME_FROM_BPM { [0, 0, 1, 1][in_bar] } else { [0, 1, 0, 1][in_bar] };
                let corner = (3 * bar + step) % 4;
                [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)][corner as usize]
            }
        };
        let (x, y) = (x * FIGURE_REACH, y * FIGURE_REACH);
        let partner = match self.pairing {
            Pairing::Alike => (x, y),
            Pairing::Mirrored => (-x, y),
            Pairing::Opposite => (x, -y),
        };
        let mut spots = [(x, y); HEADS.len()];
        for (i, spot) in spots.iter_mut().enumerate() {
            if pairs(i) {
                *spot = partner;
            }
        }
        Movement::Spots(spots)
    }

    /// A random index below `count`.
    fn pick(&mut self, count: usize) -> usize {
        (self.next_random() % count as u64) as usize
    }

    /// A random number in 0..1.
    fn unit(&mut self) -> f64 {
        (self.next_random() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next_random(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }
}

/// Whether the head at `index`, in address order, is the second of a pair: heads 2 and 4.
pub fn pairs(index: usize) -> bool {
    index % 2 == 1
}

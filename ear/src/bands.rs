//! Spectral flux from a filterbank: how much louder each octave band got from one block to the
//! next, summed over the bands. Beat trackers take their onsets from flux rather than from the
//! rise of one broadband envelope: a snare or a guitar chord that is no louder overall still
//! rises sharply in its own bands.
//!
//! The bands are summed in two parts, low and high: the kicks sound in the low part, the
//! snares and hi-hats in the high one, which is what the tempo tells the backbeat by.
//!
//! Each band's loudness is taken over the last two blocks, so a low band's single cycle does
//! not ripple it, and compressed by its logarithm, so a quiet band's rise counts like a loud
//! one's.

use crate::config as cfg;
use crate::dsp::Biquad;

struct Band {
    highpass: Biquad,
    lowpass: Biquad,
    /// The sum of squares in the block being heard, and the mean square of the one before.
    squares: f32,
    before: f32,
    /// The band's compressed loudness at the last block.
    level: f32,
    /// Whether the band is in the flux's low part.
    low: bool,
}

pub struct Bands {
    bands: Vec<Band>,
    samples: usize,
}

/// One block's flux, in its low and high parts.
#[derive(Clone, Copy, Debug)]
pub struct Flux {
    pub low: f32,
    pub high: f32,
}

impl Bands {
    /// `rate` is the input's sample rate.
    pub fn new(rate: f32) -> Self {
        assert!(cfg::FLUX_EDGES_HZ.windows(2).all(|pair| pair[0] < pair[1]), "ear: the band edges must rise");
        let top = *cfg::FLUX_EDGES_HZ.last().expect("ear: there are band edges");
        assert!(top < rate / 2.0, "ear: a band edge of {top} Hz at a sample rate of {rate} Hz");
        let bands = cfg::FLUX_EDGES_HZ
            .windows(2)
            .map(|pair| Band {
                highpass: Biquad::highpass(rate, pair[0], cfg::FILTER_Q),
                lowpass: Biquad::lowpass(rate, pair[1], cfg::FILTER_Q),
                squares: 0.0,
                before: 0.0,
                level: 0.0,
                low: pair[1] <= cfg::FLUX_LOW_MAX_HZ,
            })
            .collect();
        Self { bands, samples: 0 }
    }

    /// Takes one sample, full scale ±1.
    #[inline]
    pub fn process(&mut self, sample: f32) {
        for band in &mut self.bands {
            let y = band.lowpass.process(band.highpass.process(sample));
            band.squares += y * y;
        }
        self.samples += 1;
    }

    /// Ends the block heard since the last call, and returns its flux.
    pub fn flux(&mut self) -> Flux {
        assert!(self.samples > 0, "ear: the flux of a block of no samples");
        let mut flux = Flux { low: 0.0, high: 0.0 };
        for band in &mut self.bands {
            let mean_square = band.squares / self.samples as f32;
            let level = (1.0 + cfg::FLUX_COMPRESSION * (0.5 * (mean_square + band.before)).sqrt()).ln();
            let rise = (level - band.level).max(0.0);
            if band.low {
                flux.low += rise;
            } else {
                flux.high += rise;
            }
            band.level = level;
            band.before = mean_square;
            band.squares = 0.0;
        }
        self.samples = 0;
        flux
    }
}

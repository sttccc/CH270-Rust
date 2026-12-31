//! Per-lane response settings and bounded, session-only history.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FanResponse {
    /// Odd number of samples in the sliding median.
    pub window: u8,
    /// Number of consecutive higher requests to ignore before ramping up.
    pub rise: u8,
    /// Number of consecutive lower requests required to begin ramping down.
    pub fall: u8,
    /// Maximum duty-point changes per sample.
    pub up: u8,
    pub down: u8,
    /// Temperature hysteresis in whole degrees Celsius.
    pub band: u8,
}

impl FanResponse {
    /// Instant (legacy wire format), sensitive, balanced, quiet.
    pub const PRESETS: [Self; 4] = [
        Self::new(1, 0, 3, 100, 5, 0),
        Self::new(3, 1, 3, 15, 5, 1),
        Self::new(5, 2, 5, 8, 4, 2),
        Self::new(7, 3, 8, 5, 3, 3),
    ];

    const fn new(window: u8, rise: u8, fall: u8, up: u8, down: u8, band: u8) -> Self {
        Self {
            window,
            rise,
            fall,
            up,
            down,
            band,
        }
    }

    pub fn valid(self) -> bool {
        matches!(self.window, 1 | 3 | 5 | 7)
            && self.rise <= 5
            && (1..=10).contains(&self.fall)
            && (1..=100).contains(&self.up)
            && (1..=100).contains(&self.down)
            && self.band <= 5
    }

    pub(super) fn token(self) -> String {
        let Self {
            window,
            rise,
            fall,
            up,
            down,
            band,
        } = self;
        format!("{window}:{rise}:{fall}:{up}:{down}:{band}")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ResponseState {
    samples: [u16; 7],
    filtered: u16,
    rising: u8,
    falling: u8,
}

impl ResponseState {
    pub(super) fn temperature(&mut self, response: FanResponse, sample: u16) -> u16 {
        // The session rejects temperatures below 5.0 °C before this point.
        if self.filtered == 0 {
            self.samples.fill(sample);
            self.filtered = sample;
            return sample;
        }
        let size = usize::from(response.window);
        self.samples[..size].rotate_right(1);
        self.samples[0] = sample;
        let mut sorted = self.samples;
        sorted[..size].sort_unstable();
        let median = sorted[size / 2];
        if median.abs_diff(self.filtered) > u16::from(response.band) * 10 {
            self.filtered = median;
        }
        self.filtered
    }

    pub(super) fn command(&mut self, response: FanResponse, raw: u8, target: u8, last: u8) -> u8 {
        // Debounce the unfiltered curve in parallel with the median. A spike
        // that has already ended must never trigger a delayed increase.
        self.rising = if raw > last {
            self.rising.saturating_add(1)
        } else {
            0
        };
        self.falling = if raw < last {
            self.falling.saturating_add(1)
        } else {
            0
        };
        if target > last && self.rising > response.rise {
            raw.min(target).min(last.saturating_add(response.up))
        } else if target < last && self.falling >= response.fall {
            raw.max(target).max(last.saturating_sub(response.down))
        } else {
            last
        }
    }
}

//! Frame-time statistics a runner reports beside its captures and playtests.
//!
//! The runner measures wall time between frames itself, because capture and
//! playtest runs drive game time in fixed ticks and the engine clock then
//! no longer reflects how long a frame took.

use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Mean, 95th percentile and slowest frame of a run of frames, in milliseconds.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrameTimes {
    /// Frames measured.
    pub frames: u32,
    pub mean_ms: f64,
    /// The time 95% of the frames stayed within, by nearest rank.
    pub p95_ms: f64,
    pub max_ms: f64,
}

impl FrameTimes {
    /// Statistics of the given frame durations, or `None` when there are none.
    pub fn from_samples(samples: &[Duration]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut millis: Vec<f64> = samples
            .iter()
            .map(|sample| sample.as_secs_f64() * 1000.)
            .collect();
        millis.sort_by(f64::total_cmp);
        let count = millis.len();
        // Nearest rank: the smallest value with at least 95% of samples at or below it.
        let rank = (count * 95).div_ceil(100).max(1);
        Some(Self {
            frames: u32::try_from(count).unwrap_or(u32::MAX),
            mean_ms: round(millis.iter().sum::<f64>() / count as f64),
            p95_ms: round(millis[rank - 1]),
            max_ms: round(millis[count - 1]),
        })
    }
}

/// Microsecond precision is plenty for a report and keeps it readable.
fn round(millis: f64) -> f64 {
    (millis * 1000.).round() / 1000.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(values: &[u64]) -> Vec<Duration> {
        values.iter().copied().map(Duration::from_millis).collect()
    }

    #[test]
    fn reports_mean_nearest_rank_p95_and_max() {
        let samples: Vec<u64> = (1..=100).collect();
        let times = FrameTimes::from_samples(&ms(&samples)).unwrap();
        assert_eq!(times.frames, 100);
        assert_eq!(times.mean_ms, 50.5);
        assert_eq!(times.p95_ms, 95.);
        assert_eq!(times.max_ms, 100.);
    }

    #[test]
    fn a_single_slow_frame_shows_in_max_but_not_p95() {
        let mut samples = vec![16; 99];
        samples.push(250);
        let times = FrameTimes::from_samples(&ms(&samples)).unwrap();
        assert_eq!(times.p95_ms, 16.);
        assert_eq!(times.max_ms, 250.);
        assert_eq!(times.mean_ms, 18.34);
    }

    #[test]
    fn small_runs_and_empty_runs() {
        let times = FrameTimes::from_samples(&ms(&[7, 3])).unwrap();
        assert_eq!((times.frames, times.p95_ms, times.max_ms), (2, 7., 7.));
        let one = FrameTimes::from_samples(&[Duration::from_micros(16_667)]).unwrap();
        assert_eq!(one.mean_ms, 16.667);
        assert!(FrameTimes::from_samples(&[]).is_none());
    }
}

//! CPU time per frame of the Vulkan sub-app's render schedule, summarized as median and p95.

use core::time::Duration;

/// Frames ignored at startup, while pipelines compile and caches warm up.
pub const WARMUP_FRAMES: usize = 120;

/// Frames per reported summary.
pub const SAMPLE_FRAMES: usize = 1000;

/// Median and 95th percentile of one batch of frame times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTimeSummary {
    /// The middle sample.
    pub median: Duration,
    /// The sample below which 95% of samples fall.
    pub p95: Duration,
    /// Number of samples summarized.
    pub frames: usize,
}

/// Collects frame times after a warm-up and summarizes them in fixed-size batches.
#[derive(Debug)]
pub struct FrameTimeStats {
    warmup_remaining: usize,
    batch_size: usize,
    samples: Vec<Duration>,
}

impl FrameTimeStats {
    /// Skips `warmup` frames, then reports every `batch_size` frames.
    pub fn new(warmup: usize, batch_size: usize) -> Self {
        assert!(batch_size > 0, "a batch needs at least one frame");
        Self {
            warmup_remaining: warmup,
            batch_size,
            samples: Vec::with_capacity(batch_size),
        }
    }

    /// Adds one frame's time. Returns a summary when a batch completes.
    pub fn record(&mut self, frame_time: Duration) -> Option<FrameTimeSummary> {
        if self.warmup_remaining > 0 {
            self.warmup_remaining -= 1;
            return None;
        }
        self.samples.push(frame_time);
        if self.samples.len() < self.batch_size {
            return None;
        }
        self.samples.sort_unstable();
        let frames = self.samples.len();
        let p95_index = (frames * 95).div_ceil(100) - 1;
        let summary = FrameTimeSummary {
            median: self.samples[frames / 2],
            p95: self.samples[p95_index],
            frames,
        };
        self.samples.clear();
        Some(summary)
    }
}

impl Default for FrameTimeStats {
    fn default() -> Self {
        Self::new(WARMUP_FRAMES, SAMPLE_FRAMES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn ignores_warmup_frames() {
        let mut stats = FrameTimeStats::new(2, 1);
        assert_eq!(stats.record(ms(100)), None);
        assert_eq!(stats.record(ms(100)), None);
        let summary = stats.record(ms(5)).unwrap();
        assert_eq!(summary.median, ms(5));
    }

    #[test]
    fn reports_median_and_p95_of_a_batch() {
        let mut stats = FrameTimeStats::new(0, 20);
        // 1..=20 ms in shuffled order: median (upper middle) is 11, p95 is 19.
        let order = [
            7, 3, 20, 1, 15, 9, 12, 18, 4, 2, 16, 10, 6, 19, 13, 5, 17, 8, 14, 11,
        ];
        let mut summary = None;
        for value in order {
            summary = stats.record(ms(value));
        }
        let summary = summary.unwrap();
        assert_eq!(summary.median, ms(11));
        assert_eq!(summary.p95, ms(19));
        assert_eq!(summary.frames, 20);
    }

    #[test]
    fn starts_a_new_batch_after_reporting() {
        let mut stats = FrameTimeStats::new(0, 2);
        stats.record(ms(1));
        assert!(stats.record(ms(1)).is_some());
        assert_eq!(stats.record(ms(9)), None);
        assert_eq!(stats.record(ms(9)).unwrap().median, ms(9));
    }
}

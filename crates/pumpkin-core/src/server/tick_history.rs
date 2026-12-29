use std::time::Instant;

const SECONDS: usize = 15 * 60;

/// How many ticks ran in each of the last 15 minutes' seconds.
pub(super) struct TickHistory {
    pub(super) start: Instant,
    ticks: Box<[u32; SECONDS]>,
    /// The second of the first and of the latest tick.
    seconds: Option<(u64, u64)>,
}

impl TickHistory {
    pub(super) fn new() -> Self {
        Self {
            start: Instant::now(),
            ticks: Box::new([0; SECONDS]),
            seconds: None,
        }
    }

    pub(super) fn record(&mut self, second: u64) {
        let (first, last) = self.seconds.unwrap_or((second, second));
        // Seconds without any tick still hold the counts of 15 minutes ago.
        for skipped in (last + 1..=second).rev().take(SECONDS) {
            self.ticks[skipped as usize % SECONDS] = 0;
        }
        self.ticks[second as usize % SECONDS] += 1;
        self.seconds = Some((first, second));
    }

    /// Ticks per second over the last `window` full seconds, or as many as there are.
    ///
    /// `None` when no full second has passed.
    pub(super) fn average(&self, now: f64, window: usize) -> Option<f64> {
        let (first, last) = self.seconds?;
        let now = now as u64;
        // The first second began before the first tick.
        let from = (first + 1).max(now.saturating_sub(window.min(SECONDS - 1) as u64));
        if from >= now {
            return None;
        }
        let ticks: u32 = (from..now)
            .filter(|second| *second <= last)
            .map(|second| self.ticks[second as usize % SECONDS])
            .sum();
        Some(f64::from(ticks) / (now - from) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_count_lost_time() {
        let mut history = TickHistory::new();
        assert_eq!(history.average(5.0, 60), None);
        for second in 0..2000 {
            // Ten seconds of standing still.
            if (1980..1990).contains(&second) {
                continue;
            }
            for _ in 0..20 {
                history.record(second);
            }
        }
        assert_eq!(history.average(2000.5, 10), Some(20.0));
        assert_eq!(history.average(2000.5, 20), Some(10.0));
        assert_eq!(history.average(2000.5, 50), Some(16.0));
    }
}

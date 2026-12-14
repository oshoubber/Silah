//! Windowed OpenGL drivers can return from a synchronized swap immediately.
//! Keep one display clock. Sleep only when the swap left substantial time.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Clock {
    checked: Option<Instant>,
    interval: Option<Duration>,
    next: Option<Instant>,
}

impl Clock {
    pub fn refresh(&mut self, frame: &eframe::Frame) {
        if self
            .checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.checked = Some(Instant::now());
        let rate = frame
            .winit_window()
            .and_then(|w| w.current_monitor())
            .and_then(|m| m.refresh_rate_millihertz());
        self.set_rate(rate);
    }

    fn set_rate(&mut self, rate: Option<u32>) {
        let period = rate
            .filter(|&mhz| mhz > 0)
            .map(|mhz| Duration::from_secs_f64(1000. / f64::from(mhz)));
        if period != self.interval {
            self.next = None;
            self.interval = period;
        }
    }

    fn schedule(&mut self, now: Instant) -> Duration {
        let Some(step) = self.interval else {
            return Duration::ZERO;
        };
        let target = self.next.unwrap_or(now);
        let lead = target.saturating_duration_since(now);
        if lead > step / 4 {
            // Maintain the original deadline across small timer overshoots.
            self.next = Some(target + step);
            lead
        } else {
            // Already paced by the swap, or resuming after a stall. Do not
            // add another wait or draw a backlog of obsolete frames.
            self.next = Some(now + step);
            Duration::ZERO
        }
    }

    pub fn pace(&mut self, time: &mut Option<f64>) {
        let start = Instant::now();
        let wait = self.schedule(start);
        if !wait.is_zero() {
            std::thread::sleep(wait);
            if let Some(t) = time {
                *t += start.elapsed().as_secs_f64();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_monitor_without_double_wait_or_catchup() {
        let mut clock = Clock::default();
        let mut now = Instant::now();
        for mhz in [60_000, 144_000, 239_760, 240_000, 165_000] {
            clock.set_rate(Some(mhz));
            let step = Duration::from_secs_f64(1000. / f64::from(mhz));
            assert_eq!(clock.schedule(now), Duration::ZERO);
            now += step;
            assert_eq!(clock.schedule(now), Duration::ZERO);
            assert_eq!(clock.schedule(now + step / 8), step - step / 8);
            assert_eq!(clock.schedule(now + step + step / 4), step - step / 4);
            now += Duration::from_secs(5);
            assert_eq!(clock.schedule(now), Duration::ZERO);
            assert_eq!(clock.schedule(now), step);
        }
        clock.set_rate(None);
        assert_eq!(clock.schedule(now), Duration::ZERO);
    }
}

//! Monotonic measurement time and bounded, zero-filled minute charts.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

// Tibia's Loot Analyser measures the last hour (Tibia news archive 4160).
pub(crate) const HOUR_SECONDS: u64 = Duration::from_hours(1).as_secs();
pub type LootWindow = Recent<HOUR_SECONDS>;

#[derive(Debug, Clone)]
pub struct Clock(Instant);
impl From<Instant> for Clock {
    fn from(start: Instant) -> Self {
        Self(start)
    }
}
impl Default for Clock {
    fn default() -> Self {
        Self(Instant::now())
    }
}
impl Clock {
    pub fn seconds(&self) -> u64 {
        self.elapsed().as_secs()
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Series(VecDeque<(u64, u64)>);
impl Series {
    pub fn add(&mut self, seconds: u64, value: u64) {
        let minute = seconds / 60;
        if let Some((last, total)) = self.0.back_mut() {
            if *last == minute {
                *total = total.saturating_add(value);
                return;
            }
            if *last > minute {
                return;
            }
        }
        self.0.push_back((minute, value));
        while self.0.len() > 60 {
            self.0.pop_front();
        }
    }
    pub fn values(&self, seconds: u64) -> Vec<u64> {
        let end = seconds / 60;
        let start = end.saturating_sub(59);
        let mut values = vec![0; (end - start + 1) as usize];
        for (minute, value) in &self.0 {
            if (start..=end).contains(minute) {
                values[(*minute - start) as usize] = *value;
            }
        }
        values
    }
    pub fn chart(&self, seconds: u64) -> String {
        chart_values(&self.values(seconds))
    }
}
pub fn chart_values(values: &[u64]) -> String {
    let max = values.iter().copied().max().unwrap_or(0);
    let bars: String = values
        .iter()
        .map(|value| {
            let index = (u128::from(*value) * 7 / u128::from(max.max(1))) as usize;
            ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][index]
        })
        .collect();
    lfmt!(
        "{bars}\r\nPer minute · oldest → newest · peak {max} · up to 60 minutes",
        bars = bars,
        max = max
    )
}

pub fn per_hour(value: u64, seconds: u64) -> u64 {
    if seconds == 0 {
        return 0;
    }
    u64::try_from(u128::from(value) * 3600 / u128::from(seconds)).unwrap_or(u64::MAX)
}
pub fn eta_seconds(remaining: u64, gained: u64, seconds: u64) -> Option<u64> {
    if remaining == 0 {
        return Some(0);
    }
    if gained == 0 || seconds == 0 {
        return None;
    }
    u64::try_from((u128::from(remaining) * u128::from(seconds)).div_ceil(u128::from(gained))).ok()
}

/// One bucket per second bounds memory even when the combat feed is busy.
#[derive(Debug, Clone, Default)]
pub struct Recent<const WINDOW: u64 = 10> {
    buckets: VecDeque<(u64, u64)>,
    /// The highest rate so far, in hundredths.
    peak: u128,
}
impl<const WINDOW: u64> Recent<WINDOW> {
    pub(crate) fn add(&mut self, seconds: u64, value: u64) {
        while self
            .buckets
            .front()
            .is_some_and(|(at, _)| seconds.saturating_sub(*at) >= WINDOW)
        {
            self.buckets.pop_front();
        }
        if let Some((at, total)) = self.buckets.back_mut()
            && *at == seconds
        {
            *total = total.saturating_add(value);
            return;
        }
        if self.buckets.back().is_some_and(|(at, _)| *at > seconds) {
            return;
        }
        self.buckets.push_back((seconds, value));
    }
}
impl Recent {
    /// Adds a value whose rate over `window` can be the new peak.
    pub(crate) fn measure(&mut self, seconds: u64, value: u64, window: u64) {
        self.add(seconds, value);
        self.peak = self.peak.max(self.hundredths(seconds, window));
    }
    pub(crate) fn peak(&self) -> String {
        decimal(self.peak)
    }
    pub(crate) fn rate(&self, seconds: u64, window: u64) -> String {
        decimal(self.hundredths(seconds, window))
    }
    fn hundredths(&self, seconds: u64, window: u64) -> u128 {
        let mut first = seconds;
        let mut total = 0u128;
        for (at, value) in &self.buckets {
            if *at <= seconds && seconds - at < window {
                first = first.min(*at);
                total += u128::from(*value);
            }
        }
        // Count each second from the oldest in-window bucket through now.
        let duration = seconds - first + 1;
        total * 100 / u128::from(duration)
    }
}
fn decimal(hundredths: u128) -> String {
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

impl LootWindow {
    pub(crate) fn total(&self, seconds: u64) -> u64 {
        self.buckets
            .iter()
            .rev()
            .skip_while(|(at, _)| *at > seconds)
            .take_while(|(at, _)| seconds - at < HOUR_SECONDS)
            .fold(0u64, |total, (_, value)| total.saturating_add(*value))
    }
}

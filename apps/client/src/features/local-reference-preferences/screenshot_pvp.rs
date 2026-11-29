use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

// Status polls and analyser delivery can straddle a rendered frame or a readback.
pub(super) const PAIRING_WINDOW: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    Hit(Option<EntityRef>),
    Situation(u64),
    Timer { rank: usize, remaining_ms: u64 },
}

#[derive(Default)]
pub(super) struct Engagements {
    observed_at: Option<Instant>,
    status: Option<Vec<u64>>,
    unpaired: Vec<(Signal, Instant)>,
}

impl Engagements {
    pub(super) fn ignore_current_status(&mut self, panel: &Panel) {
        self.observed_at = panel.status_received_at;
    }

    pub(super) fn observe(
        &mut self,
        panel: &Panel,
        hits: impl ExactSizeIterator<Item = (Option<EntityRef>, Instant)>,
        enabled: bool,
    ) -> usize {
        let mut started = 0;
        let one_hit = hits.len() == 1;
        if let Some(at) = panel.status_received_at
            && Some(at) != self.observed_at
            && let Some(current) = panel
                .incoming_ids
                .as_ref()
                .or(panel.incoming_situations.as_ref())
        {
            self.observed_at = Some(at);
            if let Some(previous) = self.status.replace(current.clone())
                && enabled
            {
                let (new, replaced) = if panel.incoming_ids.is_some() {
                    let new: Vec<_> = current
                        .iter()
                        .copied()
                        .filter(|id| !previous.contains(id))
                        .map(Signal::Situation)
                        .collect();
                    let replaced = previous.iter().any(|id| !current.contains(id));
                    (new, replaced)
                } else {
                    let new: Vec<_> = current
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|&(rank, ms)| previous.get(rank).is_none_or(|old| ms > *old))
                        .map(|(rank, remaining_ms)| Signal::Timer { rank, remaining_ms })
                        .collect();
                    let replaced = current.len() < previous.len();
                    (new, replaced)
                };
                // Status has no attacker. A replacement or a batch of new situations cannot
                // safely consume an unrelated defender's first hit.
                let recent_hits = self
                    .unpaired
                    .iter()
                    .filter(|&&(signal, hit_at)| {
                        matches!(signal, Signal::Hit(_)) && within_pairing_window(hit_at, at)
                    })
                    .count();
                let pairable = new.len() == 1 && !replaced && hits.len() + recent_hits <= 1;
                for signal in new {
                    started += usize::from(self.start(signal, at, pairable));
                }
            }
        }
        if enabled {
            for (attacker, at) in hits {
                started += usize::from(self.start(Signal::Hit(attacker), at, one_hit));
            }
        } else {
            self.unpaired.clear();
        }
        let now = Instant::now();
        self.unpaired
            .retain(|&(_, at)| now.saturating_duration_since(at) <= PAIRING_WINDOW);
        started
    }

    /// An engagement requests its capture only on the first signal. A recent, unambiguous
    /// opposite signal closes the pair even if the capture has already been written.
    fn start(&mut self, signal: Signal, at: Instant, pairable: bool) -> bool {
        if !pairable {
            return true;
        }
        let hit = matches!(signal, Signal::Hit(_));
        let mut candidates = self
            .unpaired
            .iter()
            .enumerate()
            .filter(|(_, (other, time))| {
                hit != matches!(other, Signal::Hit(_)) && within_pairing_window(at, *time)
            });
        if let Some((index, _)) = candidates.next() {
            if candidates.next().is_none() {
                self.unpaired.remove(index);
                return false;
            }
        } else {
            self.unpaired.retain(|&(other, _)| signal != other);
            self.unpaired.push((signal, at));
        }
        true
    }
}

fn within_pairing_window(a: Instant, b: Instant) -> bool {
    a.max(b).duration_since(a.min(b)) <= PAIRING_WINDOW
}

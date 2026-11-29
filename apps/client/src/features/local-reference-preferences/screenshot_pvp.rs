use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DELIVERY_GRACE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    Hit(Option<[u8; 16]>),
    Status([u8; 16]),
    LegacyStatus { multiple: bool },
}

impl Signal {
    fn pairs_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::Hit(hit), Self::Status(attacker)) | (Self::Status(attacker), Self::Hit(hit)) => {
                hit == Some(attacker)
            }
            (Self::Hit(hit), Self::LegacyStatus { multiple })
            | (Self::LegacyStatus { multiple }, Self::Hit(hit)) => !multiple || hit.is_none(),
            _ => false,
        }
    }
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
        mut hits: impl ExactSizeIterator<Item = (Option<EntityRef>, Instant)>,
        enabled: bool,
    ) -> usize {
        let mut started = 0;
        if enabled && panel.situation_attacker {
            // A newly drained hit can predate the status from the same frame.
            for (attacker, at) in hits.by_ref() {
                started += usize::from(attacker.is_none_or(|entity| {
                    self.start(Signal::Hit(Some(entity.identity)), at, None)
                }));
            }
        }
        if let Some(at) = panel.status_received_at
            && Some(at) != self.observed_at
            && let Some(current) = panel
                .incoming_ids
                .as_ref()
                .or(panel.incoming_situations.as_ref())
        {
            let previous_at = self.observed_at.replace(at);
            if let Some(previous) = self.status.replace(current.clone())
                && enabled
            {
                let (new, replaced) = if panel.incoming_ids.is_some() {
                    let new = current
                        .iter()
                        .filter(|id| !previous.contains(id))
                        .map(|id| {
                            panel
                                .incoming_attackers
                                .iter()
                                .find_map(|(situation, attacker)| (id == situation).then_some(*attacker))
                        })
                        .collect::<Vec<_>>();
                    (new, previous.iter().any(|id| !current.contains(id)))
                } else {
                    // Both lists are ordered youngest first. A younger timer cannot be a
                    // continuation, so it does not consume the next previous timer.
                    let mut old = previous.iter().copied().peekable();
                    let added = current
                        .iter()
                        .filter(|&&ms| old.next_if(|&previous_ms| ms <= previous_ms).is_none())
                        .count();
                    (vec![None; added], current.len() < previous.len())
                };
                if panel.situation_attacker {
                    for attacker in new {
                        started += usize::from(attacker.is_none_or(|placement| {
                            self.start(Signal::Status(placement), at, previous_at)
                        }));
                    }
                } else if !new.is_empty() {
                    started += new.len();
                    let recent_hits = self
                        .unpaired
                        .iter()
                        .filter(|&&(signal, hit_at)| {
                            matches!(signal, Signal::Hit(_)) && within_delivery_grace(hit_at, at)
                        })
                        .count();
                    if !replaced && hits.len() + recent_hits <= 1 {
                        // The analyser coalesces anonymous hits. One such receipt can
                        // account for one capture in a batch of new legacy situations.
                        let signal = Signal::LegacyStatus {
                            multiple: new.len() > 1,
                        };
                        started -= usize::from(!self.start(signal, at, None));
                    }
                }
            }
        }
        if enabled && !panel.situation_attacker {
            let single_hit = hits.len() == 1;
            for (attacker, at) in hits {
                let hit = Signal::Hit(attacker.map(|entity| entity.identity));
                started += usize::from(!single_hit || self.start(hit, at, None));
            }
        } else if !enabled {
            self.unpaired.clear();
        }
        let now = Instant::now();
        self.unpaired.retain(|&(signal, at)| {
            let cutoff = if panel.situation_attacker && matches!(signal, Signal::Hit(Some(_))) {
                // Only a hit with a placement can match across a delayed poll.
                self.observed_at.unwrap_or(now)
            } else {
                now
            };
            cutoff.saturating_duration_since(at) <= DELIVERY_GRACE
        });
        started
    }

    /// Only the first signal requests a capture. The matching receipt can close the pair
    /// after the screenshot has already been written.
    fn start(&mut self, signal: Signal, at: Instant, previous_status_at: Option<Instant>) -> bool {
        let mut candidates = self
            .unpaired
            .iter()
            .enumerate()
            .filter(|&(_, &(other, received_at))| {
                let within_poll = matches!(signal, Signal::Status(_))
                    && received_at <= at
                    && previous_status_at.is_some_and(|previous| {
                        previous.saturating_duration_since(received_at) <= DELIVERY_GRACE
                    });
                signal.pairs_with(other) && (within_delivery_grace(at, received_at) || within_poll)
            });
        if let Some((index, _)) = candidates.next() {
            if candidates.next().is_none() {
                self.unpaired.remove(index);
                return false;
            }
        } else {
            // Keep separate legacy observations so a late hit still needs a unique match.
            if !matches!(signal, Signal::LegacyStatus { .. }) {
                self.unpaired.retain(|&(other, _)| signal != other);
            }
            self.unpaired.push((signal, at));
        }
        true
    }
}

fn within_delivery_grace(a: Instant, b: Instant) -> bool {
    a.max(b).duration_since(a.min(b)) <= DELIVERY_GRACE
}

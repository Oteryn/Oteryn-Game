use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DELIVERY_GRACE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    Hit(Option<[u8; 16]>),
    Status(Option<[u8; 16]>),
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
        let batch = hits.len() > 1;
        if enabled {
            for (attacker, at) in hits {
                let attacker = attacker.map(|entity| entity.identity);
                started += usize::from(self.start(
                    Signal::Hit(attacker),
                    at,
                    None,
                    attacker.is_some() || !batch,
                ));
            }
        } else {
            self.unpaired.clear();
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
                // Old peers can only pair an unambiguous anonymous hit and status.
                let pair_anonymous = new.len() == 1 && !replaced && !batch;
                for attacker in new {
                    started += usize::from(self.start(
                        Signal::Status(attacker),
                        at,
                        previous_at,
                        attacker.is_some() || pair_anonymous,
                    ));
                }
            }
        }
        let now = Instant::now();
        self.unpaired.retain(|&(signal, at)| {
            let cutoff = match signal {
                // Keep a hit through the next status observation even if the poll was delayed.
                Signal::Hit(_) => self.observed_at.unwrap_or(now),
                Signal::Status(_) => now,
            };
            cutoff.saturating_duration_since(at) <= DELIVERY_GRACE
        });
        started
    }

    /// Only the first signal requests a capture. The matching receipt can close the pair
    /// after the screenshot has already been written.
    fn start(
        &mut self,
        signal: Signal,
        at: Instant,
        previous_status_at: Option<Instant>,
        pairable: bool,
    ) -> bool {
        if !pairable {
            return true;
        }
        let counterpart = match signal {
            Signal::Hit(attacker) => Signal::Status(attacker),
            Signal::Status(attacker) => Signal::Hit(attacker),
        };
        if let Some(index) = self.unpaired.iter().position(|&(other, received_at)| {
            other == counterpart
                && (at.max(received_at).duration_since(at.min(received_at)) <= DELIVERY_GRACE
                    || (received_at <= at
                        && previous_status_at.is_some_and(|previous| {
                            previous.saturating_duration_since(received_at) <= DELIVERY_GRACE
                        })))
        }) {
            self.unpaired.remove(index);
            return false;
        }
        self.unpaired.retain(|&(other, _)| signal != other);
        self.unpaired.push((signal, at));
        true
    }
}

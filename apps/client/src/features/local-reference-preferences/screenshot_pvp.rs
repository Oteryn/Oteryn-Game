use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::time::{Duration, Instant};

pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);
const RETENTION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy)]
enum Signal {
    Hit(Option<[u8; 16]>),
    Status(Option<[u8; 16]>),
}

impl Signal {
    fn pairs_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::Hit(hit), Self::Status(status)) | (Self::Status(status), Self::Hit(hit)) => {
                hit == status
            }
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
        now: Instant,
        panel: &Panel,
        hits: impl Iterator<Item = (Option<EntityRef>, Instant)>,
        enabled: bool,
    ) -> usize {
        let mut started = 0;
        if enabled {
            for (attacker, at) in hits {
                started += self.account(Signal::Hit(attacker.map(|entity| entity.identity)), at);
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
            self.observed_at = Some(at);
            if let Some(previous) = self.status.replace(current.clone())
                && enabled
            {
                if panel.incoming_ids.is_some() {
                    for id in current.iter().filter(|id| !previous.contains(id)) {
                        let attacker = panel
                            .incoming_attackers
                            .iter()
                            .find_map(|(situation, attacker)| (id == situation).then_some(*attacker));
                        started += self.account(Signal::Status(attacker), at);
                    }
                } else {
                    // Both lists are ordered youngest first. A younger timer cannot be a
                    // continuation, so it does not consume the next previous timer.
                    let mut old = previous.iter().copied().peekable();
                    for &ms in current {
                        if old.next_if(|&previous_ms| ms <= previous_ms).is_none() {
                            started += self.account(Signal::Status(None), at);
                        }
                    }
                }
            }
        }
        self.unpaired
            .retain(|&(_, at)| now.saturating_duration_since(at) <= RETENTION);
        started
    }

    // The first signal requests a capture. One opposite signal can close that pair.
    fn account(&mut self, signal: Signal, at: Instant) -> usize {
        let candidate = self
            .unpaired
            .iter()
            .enumerate()
            .filter(|&(_, &(other, received_at))| {
                signal.pairs_with(other)
                    && at.max(received_at).duration_since(at.min(received_at)) <= RETENTION
            })
            .min_by_key(|&(_, &(_, received_at))| received_at);
        if let Some((index, _)) = candidate {
            self.unpaired.remove(index);
            0
        } else {
            self.unpaired.push((signal, at));
            1
        }
    }
}

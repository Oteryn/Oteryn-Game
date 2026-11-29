use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DELIVERY_GRACE: Duration = Duration::from_secs(2);
// The live PvP aggression row renews for 70 seconds when its situation ID changes.
const AGGRESSION_LIFETIME: Duration = Duration::from_secs(70);

type Placement = [u8; 16];
type Hit = (Option<EntityRef>, Instant);
type SituationKey = (u64, Placement);

struct CapturedHit {
    placement: Placement,
    received: Instant,
    first_failed_at: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegacySignal {
    Hit(Option<Placement>),
    Status { multiple: bool },
}

impl LegacySignal {
    fn pairs_with(self, other: Self) -> bool {
        match (self, other) {
            (Self::Hit(hit), Self::Status { multiple })
            | (Self::Status { multiple }, Self::Hit(hit)) => !multiple || hit.is_none(),
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct Engagements {
    observed_at: Option<Instant>,
    status: Option<Vec<u64>>,
    placed_status: Option<HashSet<SituationKey>>,
    legacy_unpaired: Vec<(LegacySignal, Instant)>,
    captured_hits: Vec<CapturedHit>,
    unpaired_situations: Vec<Placement>,
}

impl Engagements {
    pub(super) fn ignore_current_status(&mut self, panel: &Panel) {
        self.observed_at = panel.status_received_at;
    }

    pub(super) fn observe(
        &mut self,
        panel: &Panel,
        hits: impl ExactSizeIterator<Item = Hit>,
        enabled: bool,
    ) -> usize {
        if panel.situation_attacker {
            self.observe_placed(panel, hits, enabled)
        } else {
            self.observe_legacy(panel, hits, enabled)
        }
    }

    fn observe_placed(
        &mut self,
        panel: &Panel,
        hits: impl Iterator<Item = Hit>,
        enabled: bool,
    ) -> usize {
        if !enabled {
            self.captured_hits.clear();
            self.unpaired_situations.clear();
        }
        if let Some(failed_at) = panel.status_failed_at {
            self.captured_hits.retain_mut(|hit| {
                if hit.received <= failed_at {
                    hit.first_failed_at.get_or_insert(failed_at);
                }
                panel.status_non_busy_failed_at.is_none_or(|at| hit.received > at)
                    && hit.first_failed_at.is_none_or(|first| {
                        failed_at.saturating_duration_since(first) < AGGRESSION_LIFETIME
                    })
            });
        }

        let mut started = 0;
        let mut hits = hits.peekable();
        if let Some(at) = panel.status_received_at
            && Some(at) != self.observed_at
            && panel.incoming_ids.is_some()
        {
            self.observed_at = Some(at);

            if enabled {
                // A single drain can contain hits from both sides of the reply.
                while let Some(hit) = hits.next_if(|&(_, received)| received <= at) {
                    started += self.placed_hit(hit, panel);
                }
            }

            // Statuses that arrive first can pair with later hits until the next reply.
            self.unpaired_situations.clear();
            let current = panel.incoming_attackers.iter().map(|&(id, attacker, _)| (id, attacker)).collect();
            if let Some(mut previous) = self.placed_status.replace(current)
                && enabled
            {
                let requested_at = panel.status_requested_at.unwrap_or(at);
                for (id, attacker, remaining_ms) in &panel.incoming_attackers {
                    if previous.insert((*id, *attacker)) {
                        // The request time avoids adding reply transit time to the inferred start.
                        let started_at = AGGRESSION_LIFETIME
                            .checked_sub(Duration::from_millis(*remaining_ms))
                            .and_then(|age| requested_at.checked_sub(age));
                        if let Some(index) = self.captured_hits.iter().position(|hit| {
                            hit.placement == *attacker
                                && (hit.first_failed_at.is_none()
                                    || started_at.is_some_and(|start| start <= hit.received))
                        }) {
                            self.captured_hits.remove(index);
                        } else {
                            self.unpaired_situations.push(*attacker);
                            started += 1;
                        }
                    }
                }
            }
            self.captured_hits.clear();
        }
        if enabled {
            for hit in hits {
                started += self.placed_hit(hit, panel);
            }
        }
        started
    }

    fn placed_hit(&mut self, (attacker, received): Hit, panel: &Panel) -> usize {
        let Some(placement) = attacker.map(|entity| entity.identity) else {
            return 1;
        };
        if let Some(index) = self.unpaired_situations.iter().position(|attacker| *attacker == placement) {
            self.unpaired_situations.remove(index);
            0
        } else {
            if panel.status_non_busy_failed_at.is_none_or(|at| received > at) {
                self.captured_hits.push(CapturedHit {
                    placement,
                    received,
                    first_failed_at: panel.status_failed_at.filter(|&at| received <= at),
                });
            }
            1
        }
    }

    fn observe_legacy(
        &mut self,
        panel: &Panel,
        hits: impl ExactSizeIterator<Item = Hit>,
        enabled: bool,
    ) -> usize {
        let mut started = 0;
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
                let (added, replaced) = if panel.incoming_ids.is_some() {
                    (
                        current.iter().filter(|id| !previous.contains(id)).count(),
                        previous.iter().any(|id| !current.contains(id)),
                    )
                } else {
                    // Both lists are ordered youngest first. A younger timer cannot be a
                    // continuation, so it does not consume the next previous timer.
                    let mut old = previous.iter().copied().peekable();
                    let added = current
                        .iter()
                        .filter(|&&ms| old.next_if(|&previous_ms| ms <= previous_ms).is_none())
                        .count();
                    (added, current.len() < previous.len())
                };
                if added != 0 {
                    started += added;
                    let recent_hits = self
                        .legacy_unpaired
                        .iter()
                        .filter(|&&(signal, hit_at)| {
                            matches!(signal, LegacySignal::Hit(_)) && within_delivery_grace(hit_at, at)
                        })
                        .count();
                    if !replaced && hits.len() + recent_hits <= 1 {
                        // The analyser coalesces anonymous hits. One such receipt can
                        // account for one capture in a batch of new legacy situations.
                        let signal = LegacySignal::Status { multiple: added > 1 };
                        started -= usize::from(!self.start_legacy(signal, at));
                    }
                }
            }
        }
        if enabled {
            let single_hit = hits.len() == 1;
            for (attacker, at) in hits {
                let hit = LegacySignal::Hit(attacker.map(|entity| entity.identity));
                started += usize::from(!single_hit || self.start_legacy(hit, at));
            }
        } else {
            self.legacy_unpaired.clear();
        }
        let now = Instant::now();
        self.legacy_unpaired
            .retain(|&(_, at)| now.saturating_duration_since(at) <= DELIVERY_GRACE);
        started
    }

    fn start_legacy(&mut self, signal: LegacySignal, at: Instant) -> bool {
        let mut candidates = self
            .legacy_unpaired
            .iter()
            .enumerate()
            .filter(|&(_, &(other, received_at))| {
                signal.pairs_with(other) && within_delivery_grace(at, received_at)
            });
        if let Some((index, _)) = candidates.next() {
            if candidates.next().is_none() {
                self.legacy_unpaired.remove(index);
                return false;
            }
        } else {
            // Keep separate legacy observations so a late hit still needs a unique match.
            if !matches!(signal, LegacySignal::Status { .. }) {
                self.legacy_unpaired.retain(|&(other, _)| signal != other);
            }
            self.legacy_unpaired.push((signal, at));
        }
        true
    }
}

fn within_delivery_grace(a: Instant, b: Instant) -> bool {
    a.max(b).duration_since(a.min(b)) <= DELIVERY_GRACE
}

use super::Pixels;
use crate::screenshots::PvpCaptureReport;
use oteryn_client_ui::party_skull::Panel;
use oteryn_session::EntityRef;
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DELIVERY_GRACE: Duration = Duration::from_secs(2);
// The live PvP aggression row renews for 70 seconds when its situation ID changes.
const AGGRESSION_LIFETIME: Duration = Duration::from_secs(70);

type Placement = [u8; 16];
type Hit = (Option<EntityRef>, Instant);

pub(crate) type PvpHitFrames = Vec<(Placement, Instant)>;

struct Candidate {
    attacker: Placement,
    received: Instant,
    pixels: Arc<Pixels>,
}

#[derive(Default)]
pub(super) struct PlacedEngagements {
    seen: HashSet<u64>,
    hits: PvpHitFrames,
    candidates: VecDeque<Candidate>,
    pending: VecDeque<(u64, Option<Arc<Pixels>>)>,
}

impl PlacedEngagements {
    pub(super) fn observe(
        &mut self,
        now: Instant,
        reports: impl Iterator<Item = PvpCaptureReport>,
        hits: impl Iterator<Item = Hit>,
    ) {
        let recent = |at| now.saturating_duration_since(at) <= DELIVERY_GRACE;
        self.hits.retain(|&(_, at)| recent(at));
        self.candidates.retain(|candidate| recent(candidate.received));
        self.hits.extend(hits.filter_map(|(attacker, at)| {
            recent(at).then_some((attacker?.identity, at))
        }));
        for report in reports {
            self.observe_report(report);
        }
    }

    fn observe_report(&mut self, report: PvpCaptureReport) {
        let at = report.received_at;
        for (id, attacker, remaining_ms) in report.incoming {
            if !self.seen.insert(id) {
                continue;
            }
            // The server sampled before receipt. A hit before the latest possible start
            // could belong to another engagement, so use a fresh frame in that case.
            let latest_start = AGGRESSION_LIFETIME
                .checked_sub(Duration::from_millis(remaining_ms))
                .and_then(|age| at.checked_sub(age));
            let latest = self.candidates.iter().enumerate()
                .filter(|(_, candidate)| {
                    candidate.attacker == attacker
                        && candidate.received <= at
                        && latest_start.is_some_and(|start| candidate.received >= start)
                })
                .max_by_key(|(_, candidate)| candidate.received)
                .map(|(index, _)| index);
            let image = latest.and_then(|index| self.candidates.remove(index)).map(|candidate| candidate.pixels);
            self.pending.push_back((id, image));
        }
        for id in report.outgoing {
            if self.seen.insert(id) {
                // The status protocol carries no opponent placement for outgoing rows.
                self.pending.push_back((id, None));
            }
        }
    }

    pub(super) fn cancel(&mut self) {
        self.pending.clear();
        self.discard_frames();
    }

    pub(super) fn discard_frames(&mut self) {
        self.hits.clear();
        self.candidates.clear();
        for (_, candidate) in &mut self.pending {
            *candidate = None;
        }
    }

    pub(super) fn has_hits(&self) -> bool {
        !self.hits.is_empty()
    }

    pub(super) fn take_hits(&mut self) -> PvpHitFrames {
        std::mem::take(&mut self.hits)
    }

    pub(super) fn buffer_hits(&mut self, now: Instant, hits: PvpHitFrames, pixels: Pixels) {
        let pixels = Arc::new(pixels);
        self.candidates.extend(
            hits.into_iter()
                .filter(|&(_, received)| now.saturating_duration_since(received) <= DELIVERY_GRACE)
                .map(|(attacker, received)| Candidate {
                    attacker,
                    received,
                    pixels: Arc::clone(&pixels),
                }),
        );
        while self.candidates.iter().map(|candidate| candidate.pixels.rgba.len()).sum::<usize>() > 64 << 20 {
            self.candidates.pop_front();
        }
    }

    pub(super) fn pending(&self) -> Option<&(u64, Option<Arc<Pixels>>)> {
        self.pending.front()
    }

    pub(super) fn complete(&mut self, id: u64) {
        if self.pending.front().is_some_and(|(pending, _)| *pending == id) {
            self.pending.pop_front();
        }
    }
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
    legacy_unpaired: Vec<(LegacySignal, Instant)>,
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
        self.observe_legacy(panel, hits, enabled)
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

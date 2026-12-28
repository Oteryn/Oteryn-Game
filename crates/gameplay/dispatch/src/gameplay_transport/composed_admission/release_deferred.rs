//! LOGDBG-C: why an expired grace was not released on this attempt. Diagnostics only: the
//! release loop decides exactly as before, and a report never awaits or blocks it.

#[cfg(test)]
#[allow(unused_imports)]
use std::time::{Duration, Instant};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::release_deferred::{REASONS, REPORT_INTERVAL, Slot, admit, release_deferred_line};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::release_deferred::{DeferReason, ExpiredGrace, report_release_deferred};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    fn empty() -> [Slot; REASONS] {
        [Slot {
            last: None,
            suppressed: 0,
        }; REASONS]
    }

    #[test]
    fn a_stuck_reason_reports_once_per_interval_with_the_suppressed_count() {
        let mut slots = empty();
        let start = Instant::now();
        assert_eq!(admit(&mut slots, DeferReason::FenceWait, start), Some(0));
        for step in 1..=3 {
            let now = start + Duration::from_secs(step);
            assert_eq!(admit(&mut slots, DeferReason::FenceWait, now), None);
        }
        // Another reason is limited on its own.
        assert_eq!(admit(&mut slots, DeferReason::InFight, start), Some(0));
        let later = start + REPORT_INTERVAL;
        assert_eq!(admit(&mut slots, DeferReason::FenceWait, later), Some(3));
        assert_eq!(admit(&mut slots, DeferReason::FenceWait, later), None);
    }

    #[test]
    fn every_reason_has_its_own_slot_and_a_distinct_token() {
        let all = [
            DeferReason::SessionMoved,
            DeferReason::FactsUnavailable,
            DeferReason::InFight,
            DeferReason::DeathSettlement,
            DeferReason::ActivityHeld,
            DeferReason::ActivityHandoff,
            DeferReason::ActivityReturn,
            DeferReason::TimedEquipment,
            DeferReason::CommandFollowUp,
            DeferReason::ItemEffects,
            DeferReason::FenceWait,
            DeferReason::FenceRefused,
            DeferReason::SpellSave,
            DeferReason::MonkSave,
            DeferReason::GourmetCheckpoint,
            DeferReason::ConditionsSave,
            DeferReason::PositionPending,
            DeferReason::KillsDeferred,
            DeferReason::ListSave,
            DeferReason::UnendedUnknown,
            DeferReason::NotExpired,
            DeferReason::ReleaseUnknown,
            DeferReason::AttemptsExhausted,
        ];
        assert_eq!(all.len(), REASONS);
        let mut slots = empty();
        let now = Instant::now();
        let mut tokens = std::collections::BTreeSet::new();
        for reason in all {
            assert_eq!(admit(&mut slots, reason, now), Some(0));
            assert!(tokens.insert(reason.token()));
        }
    }

    #[test]
    fn the_line_names_the_reason_wait_and_generations_without_identities() {
        let grace = ExpiredGrace {
            grace_deadline: 1_700_000_000,
            control_loss_epoch: 4,
            connection_generation: 7,
        };
        let line = release_deferred_line(DeferReason::FenceWait, grace, 3, 2, 1_700_000_012_345);
        let text = line.render("oteryn-game-server", 0);
        for expected in [
            "event=release_deferred",
            "reason=fence_wait",
            "waited_ms=12345",
            "attempts=3",
            "control_loss_epoch=4",
            "connection_generation=7",
            "suppressed=2",
        ] {
            assert!(text.contains(expected), "{expected} missing in {text}");
        }
    }
}

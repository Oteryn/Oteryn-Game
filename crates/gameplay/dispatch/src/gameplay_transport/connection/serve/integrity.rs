//! SEC-1: bounded command work and anonymous, coalesced server refusal observations.
//! These are operational observations, never bot verdicts or sanction inputs.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use std::time::Duration;
#[cfg(test)]
#[allow(unused_imports)]
use tokio::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::integrity::{COMMANDS_PER_SECOND, WINDOW};
pub(in crate::gameplay_transport::connection) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::integrity::refusal;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::integrity::Integrity;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::integrity::has_typed_guard_refusal;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn sec1_existing_typed_refusals_are_coalesced_without_flagging_success()
    -> Result<(), &'static str> {
        // Keep observe's real clock behind the explicit test clock.
        let now = Instant::now() + Duration::from_secs(3600);
        let mut gate = Integrity::default();
        gate.emitted_at = Some(now);
        gate.observe(&Dispatch::Step(StepOutcome::too_early(), 0));
        for disposition in [UseDisposition::Exhausted, UseDisposition::TooFar] {
            gate.observe(&Dispatch::Use(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            }));
        }
        for disposition in [
            SpellCastDisposition::CoolingDown,
            SpellCastDisposition::TargetIllegal,
        ] {
            gate.observe(&Dispatch::Spell(SpellCastOutcome {
                refusal_detail: None,
                disposition,
                vitals: None,
            }));
        }
        gate.observe(&Dispatch::ItemMove(
            ItemMoveOutcome::TooFar,
            Vec::new(),
            None,
        ));
        gate.observe(&Dispatch::UseItem(OpenDecision::TooFar, None));
        gate.observe(&Dispatch::Attack(AttackIntentDisposition::TargetNotVisible));
        gate.observe(&Dispatch::Spell(SpellCastOutcome {
            refusal_detail: None,
            disposition: SpellCastDisposition::Cast,
            vitals: None,
        }));
        gate.observe(&Dispatch::Unregistered);
        let event = gate.take(now + WINDOW).ok_or("coalesced refusals")?;
        assert_eq!(
            (event.flood, event.cadence, event.exhaust, event.reach),
            (0, 1, 2, 5)
        );
        assert!(!gate.counts.any());
        Ok(())
    }

    #[test]
    fn sec1_sliding_window_and_audit_are_bounded() -> Result<(), &'static str> {
        // Keep observe's real clock behind the explicit test clock.
        let now = Instant::now() + Duration::from_secs(3600);
        let mut gate = Integrity::default();
        for _ in 0..COMMANDS_PER_SECOND {
            assert!(gate.due(now).is_none());
            gate.charge(now);
        }
        assert_eq!(gate.due(now), Some(now + WINDOW));
        assert!(gate.due(now + WINDOW).is_none());
        gate.counts.flood = 1;
        assert_eq!(gate.take(now).ok_or("first event")?.flood, 1);
        gate.counts.exhaust = u64::MAX;
        gate.observe(&Dispatch::Spell(SpellCastOutcome {
            refusal_detail: None,
            disposition: SpellCastDisposition::CoolingDown,
            vitals: None,
        }));
        assert!(gate.take(now).is_none());
        assert_eq!(
            gate.take(now + WINDOW).ok_or("coalesced")?.exhaust,
            u64::MAX
        );
        assert!(gate.take(now + WINDOW + WINDOW).is_none());
        Ok(())
    }
}

//! W09: ordinary USE reaches the instant Kooldown Aid owner before the Cube owner.
//! A historical receipt is returned without resetting later spells. Only a retained,
//! exact PREPARE may apply the instant effect after a known commit, once, in the item lane.

use super::super::*;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::drome_cube::ports::kooldown_aid::clear_kooldown_cooldowns;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::drome_cube::ports::kooldown_aid::test_faults;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn lose_next_kooldown_ack() {
        test_faults::STALL_ACK.set(true);
        test_faults::NO_HOLDER_EVIDENCE.set(true);
        super::super::super::FAIL_NEXT_CONSUMABLE_LOOKUP.set(true);
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn stall_next_kooldown_ack() {
        test_faults::STALL_ACK.set(true);
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn time_out_next_kooldown_after_commit() {
        test_faults::STALL_ACK.set(true);
        test_faults::WAIT_FOR_ROUTE_DEADLINE.set(true);
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn hold_next_kooldown_finish() {
        test_faults::HOLD_FINISH.set(true);
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn interrupt_next_kooldown_commit() {
        test_faults::INTERRUPT_COMMIT.set(true);
    }

    pub(in crate::gameplay_transport) async fn use_kooldown_aid_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_kooldown_aid_impl(actor, command, intent, source)
            .await
    }

    pub(in crate::gameplay_transport) fn finish_resumed_kooldown_aid(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &mut crate::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items()
            .finish_resumed_kooldown_aid(runtime, states, actor, session)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::clear_kooldown_cooldowns;
    use crate::spell::{Cooldowns, STAIRHOP_COOLDOWN_KEY};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    #[test]
    fn kooldown_expires_all_spell_entries_but_keeps_movement_pacification() {
        let now = SemanticTimeMicros::from_micros(10);
        let future = SemanticTimeMicros::from_micros(1_000);
        let mut cooldowns = Cooldowns {
            spells: [("known".into(), future), ("not_in_book".into(), future)].into(),
            groups: [
                ("attack".into(), future),
                ("healing".into(), future),
                (STAIRHOP_COOLDOWN_KEY.into(), future),
            ]
            .into(),
        };
        clear_kooldown_cooldowns(&mut cooldowns, now);
        assert_eq!(cooldowns.spells.len(), 2);
        assert!(cooldowns.spells.values().all(|deadline| *deadline == now));
        assert_eq!(cooldowns.groups.get("attack"), Some(&now));
        assert_eq!(cooldowns.groups.get("healing"), Some(&now));
        assert_eq!(cooldowns.groups.get(STAIRHOP_COOLDOWN_KEY), Some(&future));
        assert_eq!(cooldowns.groups.len(), 3);
        let once = cooldowns.clone();
        clear_kooldown_cooldowns(&mut cooldowns, now);
        assert_eq!(cooldowns, once);
    }
}

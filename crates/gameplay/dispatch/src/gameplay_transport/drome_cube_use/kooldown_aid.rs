//! W09: ordinary USE reaches the instant Kooldown Aid owner before the Cube owner.
//! A historical receipt is returned without resetting later spells. Only a retained,
//! exact PREPARE may apply the instant effect after a known commit, once, in the item lane.

use super::super::super::{ConsumableReceipt, ConsumableSettlement};
use super::super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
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

    pub(in crate::gameplay_transport) async fn commit_kooldown_attempt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: ItemUseRequest,
        wire: &[u8],
        mut permit: SpellLanePermit,
    ) -> Result<UseOutcome, ()> {
        let fence = command.item_fence.ok_or(())?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        self.retain_consumable(command, fence, ConsumableReceipt::KooldownAid);
        let retry = AdmissionRetryBudget::for_command(self.root);
        let commit = retry_item_use_holder(&retry, async || {
            self.root
                .commit_kooldown_aid(
                    self.character,
                    self.holder,
                    fence,
                    request.clone(),
                    wire.to_vec(),
                )
                .await
        });
        #[cfg(test)]
        let commit = async {
            if test_faults::STALL_ACK.replace(false) {
                let (outcome, reached_commit) =
                    crate::durability::with_stalled_commit_response(commit).await;
                assert!(reached_commit);
                if test_faults::WAIT_FOR_ROUTE_DEADLINE.replace(false) {
                    std::future::pending::<()>().await;
                }
                if test_faults::NO_HOLDER_EVIDENCE.replace(false) {
                    return Err(ItemUseError::Unavailable(
                        DurabilityError::InvalidStoredState,
                    ));
                }
                return outcome;
            }
            if test_faults::INTERRUPT_COMMIT.replace(false) {
                let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                return crate::durability::with_commit_transport_loss(armed, commit).await;
            }
            commit.await
        };
        let written = commit.await;
        let reply = match written {
            Ok(_) => outcome(UseDisposition::Committed),
            Err(error) if item_use_commit_unknown(&error) => {
                // Keep the spell lane across the receipt and reset so another cast
                // cannot arm a new cooldown between the activation and its effect.
                #[cfg(test)]
                if test_faults::HOLD_FINISH.get() {
                    assert!(
                        self.spell_lane.try_acquire().is_none(),
                        "the competing cast got the lane before the reset"
                    );
                }
                // The COMMIT may have retired the holder. Keep the logical lane
                // reserved while releasing its no-holder-wait permit for the read.
                use crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit;
                let lane = permit.detach_receipt((), |()| {
                    Box::new(UnresolvedSpellCommit::KooldownAidReadCancelled)
                });
                let retry = AdmissionRetryBudget::for_command(self.root);
                let receipt = self
                    .current_kooldown_aid_receipt(&retry, fence, command_ref, wire)
                    .await;
                drop(retry);
                (permit, ()) = lane.resume().await.ok_or(())?;
                #[cfg(test)]
                let receipt = super::super::super::fail_consumable_lookup(receipt);
                match ConsumableSettlement::from(receipt) {
                    ConsumableSettlement::Committed => outcome(UseDisposition::Committed),
                    ConsumableSettlement::NotCommitted => reject_unavailable_use(),
                    ConsumableSettlement::IssuedUnknown => return Err(()),
                }
            }
            Err(ItemUseError::Unavailable(_)) => reject_unavailable_use(),
            Err(ItemUseError::Cooldown) => outcome(UseDisposition::Exhausted),
            Err(ItemUseError::StaleState) => outcome(UseDisposition::StaleState),
            Err(_) => outcome(UseDisposition::Rejected),
        };
        let settled = self
            .finish_kooldown_aid(actor, command, wire, reply.disposition)
            .await;
        drop(permit);
        settled?;
        self.complete_consumable(command, reply.disposition);
        Ok(reply)
    }

    async fn finish_kooldown_aid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        wire: &[u8],
        disposition: UseDisposition,
    ) -> Result<(), ()> {
        self.items()
            .finish_kooldown_aid(actor, command, wire, disposition)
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

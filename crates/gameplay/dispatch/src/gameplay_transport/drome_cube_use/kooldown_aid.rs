//! W09: ordinary USE reaches the instant Kooldown Aid owner before the Cube owner.
//! A historical receipt is returned without resetting later spells. Only a retained,
//! exact PREPARE may apply the instant effect after a known commit, once, in the item lane.

use super::super::super::{ConsumableReceipt, ConsumableSettlement};
use super::super::*;
use crate::durability::item_use::concoction::kooldown_aid::KOOLDOWN_AID_KEY;
use crate::durability::spell_owner_commit::SpellLanePermit;

const RESET_TEXT: &str = "Your spells are no longer on cooldown.";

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
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
            || !matches!(
                intent.target,
                UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
            )
        {
            return Ok(None);
        }
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        if fence.game_session_id != command.game_session_id {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let wire = match crate::gameplay_transport::connection::original_wire(
            command_ref,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        ) {
            Some(wire) => wire,
            None => encode_item_use_intent(intent).map_err(|_| ())?,
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let preflight = retry_cube_read(&retry, "kooldown_aid_receipt", || async {
            let permit = self.queued_spell_lane().await?;
            let pending = {
                let runtime = self.runtime.lock().await;
                let mut states = self.states.spell_states.lock().await;
                states
                    .item_uses
                    .gate(&runtime, actor, command.game_session_id)
                    .and_then(|gate| gate.cube_pending.clone())
            };
            let retained = pending.as_ref().is_some_and(|pending| {
                pending.request.kind == ItemUseKind::Concoction
                    && pending.request.command_id == command.command_id
                    && pending.concoction_wire.as_deref() == Some(wire.as_slice())
            });
            let receipt = if retained {
                self.root
                    .read_current_kooldown_aid_receipt(
                        self.character,
                        self.holder,
                        fence,
                        command_ref,
                        wire.clone(),
                    )
                    .await
            } else {
                self.root
                    .read_kooldown_aid_receipt(self.character, fence, command_ref, wire.clone())
                    .await
            };
            match receipt {
                Err(ItemUseError::Unavailable(error)) => Err(error.into()),
                receipt => Ok((permit, pending, retained, receipt)),
            }
        })
        .await;
        let Ok((permit, pending, retained, receipt)) = preflight else {
            return self.drome_preflight_unavailable(actor, command).await;
        };
        match receipt {
            Ok(true) => {
                self.finish_kooldown_aid(actor, command, &wire, UseDisposition::Committed)
                    .await?;
                return Ok(Some(outcome(UseDisposition::Committed)));
            }
            Ok(false) => {}
            Err(_) if retained => return Err(()),
            Err(_) => return Ok(Some(outcome(UseDisposition::Rejected))),
        }
        if let Some(pending) = pending.as_ref()
            && pending.request.kind == ItemUseKind::Concoction
            && pending.request.command_id == command.command_id
        {
            if pending.concoction_wire.as_deref() != Some(wire.as_slice()) {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            if !self.cube_actor_live(actor, command.game_session_id).await {
                return Err(());
            }
            return self
                .commit_kooldown_attempt(actor, command, pending.request.clone(), &wire, permit)
                .await
                .map(Some);
        }
        let native = match self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        {
            Some(native) => native,
            None => return Ok(None),
        };
        let index = {
            let runtime = self.runtime.lock().await;
            match pinned_index(&runtime, self.active_generation) {
                Some(index) => index,
                None => return Ok(None),
            }
        };
        let wanted = match intent.target {
            UseTarget::ItemByDefinition(id) => {
                let Some((key, revision)) = index.definition_at(id) else {
                    return Ok(None);
                };
                if key != KOOLDOWN_AID_KEY {
                    return Ok(None);
                }
                Some(TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: revision.into(),
                })
            }
            _ => None,
        };
        let inventory = match retry_item_use_holder(&retry, async || {
            self.root
                .read_item_use_inventory(self.character, self.holder, fence)
                .await
        })
        .await
        {
            Ok(inventory) => inventory,
            Err(ItemUseError::Unavailable(_)) => {
                return self.drome_preflight_unavailable(actor, command).await;
            }
            Err(_) => return Ok(Some(outcome(UseDisposition::Rejected))),
        };
        let Some(bag) = inventory.backpack.as_ref() else {
            return Ok(None);
        };
        let entries = || {
            bag.entries
                .iter()
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
        };
        let resolved = match source {
            Some(ItemKey::Instance(id)) => {
                entries().find(|entry| entry.item.item_instance_id == id)
            }
            _ => None,
        };
        if wanted.is_none()
            && resolved.is_none_or(|entry| entry.item.definition.production_key != KOOLDOWN_AID_KEY)
        {
            return Ok(None);
        }
        if pending.is_some() {
            return Ok(Some(outcome(UseDisposition::Exhausted)));
        }
        if !self.cube_actor_live(actor, command.game_session_id).await {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let reserved = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
            else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            if let Err(refusal) = gate.admit(command.command_id, self.owner_ms()) {
                return Ok(Some(outcome(refusal)));
            }
            gate.unspendable.clone()
        };
        let source_id = if let Some(wanted) = wanted {
            match inventory.first_unreserved(&wanted, &reserved) {
                Ok(id) => id,
                Err(_) => return Ok(Some(outcome(UseDisposition::NothingToUse))),
            }
        } else {
            match resolved {
                Some(entry) => entry.item.item_instance_id,
                None => return Ok(Some(outcome(UseDisposition::StaleState))),
            }
        };
        let Some(entry) = entries().find(|entry| entry.item.item_instance_id == source_id) else {
            return Ok(Some(outcome(UseDisposition::StaleState)));
        };
        if entry.item.definition.family != "Item"
            || entry.item.definition.production_key != KOOLDOWN_AID_KEY
            || native
                .item_policy(KOOLDOWN_AID_KEY, &entry.item.definition.revision_ref)
                .is_none()
            || !self
                .states
                .player_trades
                .physical(command.game_session_id, Some(source_id))
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let request = ItemUseRequest {
            kind: ItemUseKind::Concoction,
            command_id: command.command_id,
            content_revision: inventory.content_revision.clone(),
            ruleset_revision: inventory.ruleset_revision.clone(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            transaction_id: crate::operator_files::uuid_v7().map_err(|_| ())?,
            event_id: crate::operator_files::uuid_v7().map_err(|_| ())?,
            occurred_at_unix_ms: super::super::super::unix_ms()?,
            server_build_id: SERVER_BUILD_ID.into(),
            source_item_instance_id: source_id,
            source_definition: entry.item.definition.clone(),
            source_quantity_before: entry.item.quantity,
            flask: ItemUseFlaskPlan::None,
        };
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
            else {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            };
            if let Err(refusal) =
                gate.prepare_concoction(request.clone(), wire.clone(), self.owner_ms())
            {
                return Ok(Some(outcome(refusal)));
            }
        }
        self.commit_kooldown_attempt(actor, command, request, &wire, permit)
            .await
            .map(Some)
    }

    async fn current_kooldown_aid_receipt(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
        wire: &[u8],
    ) -> Result<bool, ItemUseError> {
        retry_cube_read(retry, "kooldown_aid_current_receipt", || {
            self.root.read_current_kooldown_aid_receipt(
                self.character,
                self.holder,
                fence,
                command,
                wire.to_vec(),
            )
        })
        .await
    }

    async fn commit_kooldown_attempt(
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

    /// No await between applying the runtime effect and releasing its retained PREPARE.
    /// Historical reads alone never reset later spells or release another command's source.
    async fn finish_kooldown_aid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        wire: &[u8],
        disposition: UseDisposition,
    ) -> Result<(), ()> {
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let ours = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
                .and_then(|gate| gate.cube_pending.as_ref())
                .is_some_and(|pending| {
                    pending.request.kind == ItemUseKind::Concoction
                        && pending.request.command_id == command.command_id
                        && pending.concoction_wire.as_deref() == Some(wire)
                });
            if !ours {
                return Ok(());
            }
            let fence = command.item_fence.ok_or(())?;
            if !states.current_cooldown_transport(
                actor,
                command.game_session_id,
                fence.connection_generation.get(),
            ) {
                return Err(());
            }
        }
        if disposition != UseDisposition::Committed {
            self.finish_cube(actor, command, disposition).await;
            return Ok(());
        }
        #[cfg(test)]
        let held = if test_faults::HOLD_FINISH.replace(false) {
            use crate::durability::{CheckoutOutcome, DurabilityError};

            match self.root.checkout_ready().checkout_outcome() {
                CheckoutOutcome::Acquired(holder) => Some(holder),
                CheckoutOutcome::Busy(_) => {
                    unreachable!("ready slot busy after reading the receipt")
                }
                CheckoutOutcome::Failed(
                    error @ (DurabilityError::Unavailable | DurabilityError::RootNotReady),
                ) => unreachable!("ready slot unavailable after reading the receipt: {error}"),
                CheckoutOutcome::Failed(error) => {
                    unreachable!("ready slot checkout failed after reading the receipt: {error}")
                }
            }
        } else {
            None
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let applied = self.apply_kooldown_aid(
            &runtime,
            &mut states,
            actor,
            command.game_session_id,
            command.command_id,
        );
        drop(states);
        drop(runtime);
        #[cfg(test)]
        if let Some(mut holder) = held {
            holder
                .return_to_pool_observed_until(
                    std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
                )
                .await;
        }
        if matches!(applied, Ok(true)) {
            self.kooldown_aid_notice(command.game_session_id);
        }
        if applied.is_err() {
            crate::gameplay_transport::operator_event(
                "event=kooldown_aid_live_effect_deferred reason=actor_fence",
            );
        }
        applied.map(|_| ())
    }

    pub(in crate::gameplay_transport) fn finish_resumed_kooldown_aid(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &mut crate::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let command = states
            .item_uses
            .0
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .and_then(|(_, _, gate)| gate.cube_pending.as_ref())
            .filter(|pending| pending.recovered_concoction)
            .map(|pending| pending.request.command_id);
        command.is_some_and(|command| {
            self.apply_kooldown_aid(runtime, states, actor, session, command) == Ok(true)
        })
    }

    fn apply_kooldown_aid(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &mut crate::gameplay_transport::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        command: u64,
    ) -> Result<bool, ()> {
        if runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
            || pinned_index(runtime, self.active_generation).is_none()
        {
            return Err(());
        }
        let actor_index = states
            .actors
            .iter()
            .position(|(present, held, _)| *present == actor && *held == session)
            .ok_or(())?;
        // The source-qualified reset helper is intentionally independent of casting Focus:
        // it must not spend Harmony, heal, arm a stance or rearm any spell cooldown.
        if !states
            .item_uses
            .gate(runtime, actor, session)
            .is_some_and(|gate| gate.finish_cube(command, UseDisposition::Committed))
        {
            return Ok(false);
        }
        let (_, _, state) = states.actors.get_mut(actor_index).ok_or(())?;
        let before = state.cooldowns.clone();
        let now = self.owner_now();
        clear_kooldown_cooldowns(&mut state.cooldowns, now);
        states.record_cooldown_changes(
            runtime,
            actor,
            session,
            &before,
            &states.actors[actor_index].2.cooldowns,
            None,
            Some(crate::gameplay_transport::spell_cooldowns::CooldownCommit {
                command_id: command,
                clock_us: now.get(),
            }),
        );
        states.owner_wake.notify_one();
        Ok(true)
    }

    pub(in crate::gameplay_transport) fn kooldown_aid_notice(&self, session: GameSessionId) {
        self.states.tutorial_sessions.notice(
            session,
            oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(RESET_TEXT.into()),
        );
    }
}

/// Crystal 201189f8 player.cpp:10468-10487 expires individual and group spell
/// conditions without a book/Harmony filter. It does not remove other conditions.
/// Preserve the map entries and expire them at the current semantic time; movement
/// pacification shares this owner but is not a spell-group condition.
fn clear_kooldown_cooldowns(
    cooldowns: &mut crate::spell::Cooldowns,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) {
    for deadline in cooldowns.spells.values_mut() {
        *deadline = now;
    }
    for (key, deadline) in &mut cooldowns.groups {
        if key != crate::spell::STAIRHOP_COOLDOWN_KEY {
            *deadline = now;
        }
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) mod test_faults {
    use std::cell::Cell;
    thread_local! {
        pub(super) static NO_HOLDER_EVIDENCE: Cell<bool> = const { Cell::new(false) };
        pub(super) static WAIT_FOR_ROUTE_DEADLINE: Cell<bool> = const { Cell::new(false) };
        pub(super) static STALL_ACK: Cell<bool> = const { Cell::new(false) };
        pub(super) static HOLD_FINISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub(super) static INTERRUPT_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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

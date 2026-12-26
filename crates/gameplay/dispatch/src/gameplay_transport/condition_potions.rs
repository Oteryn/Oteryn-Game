//! Q4/Q6 condition potions, composed with the existing item-use gate, physical actor
//! reservation, player condition owner, fenced burn and unresolved spell lane.
//! Crystal 201189f `potions.lua:1-31,52-54,63,78-80,125-129,141-147`.
use super::*;
use crate::durability::item_use::condition_potions::PreparedConditionPotion;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::runtime_actor_spell_types::{
    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
};
use crate::foundation::{
    ApplicationFacts, CommandId, CommandRef, ConditionDefinition, ConditionSourceKind,
    ConditionStore, StagedSpellBatch,
};
use crate::gameplay_transport::actor_spell::{
    PlayerBatchPreflight, check_committed_owner_batch, install_owner_batch, stage_player_batch,
};
#[cfg(test)]
use oteryn_gameplay_progression::condition_potions::ConditionPotion;
use oteryn_gameplay_progression::condition_potions::{DEFINITION_REVISION, PotionCondition};

#[derive(Debug)]
pub(in crate::gameplay_transport) struct PendingConditionPotion {
    fence: CurrentCharacterItemFence,
    request: ItemUseRequest,
    application: PreparedConditionPotion,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
}

fn park(attempt: PendingConditionPotion) -> Box<dyn std::any::Any + Send> {
    Box::new(crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::ConditionPotion(Box::new(attempt)))
}

fn vocation_name(vocation: Vocation) -> &'static str {
    match base_vocation(vocation) {
        ReferenceBaseVocation::None => "none",
        ReferenceBaseVocation::Sorcerer => "sorcerer",
        ReferenceBaseVocation::Druid => "druid",
        ReferenceBaseVocation::Paladin => "paladin",
        ReferenceBaseVocation::Knight => "knight",
        ReferenceBaseVocation::Monk => "monk",
    }
}

/// Typed source values enter the one existing condition store; its expiry, conflict slot,
/// suppression and KeptCurrent rules remain authoritative.
#[cfg(test)]
fn prepared_conditions(
    before: &ConditionStore<String>,
    potion: ConditionPotion,
    now_us: u64,
    digest: [u8; 32],
    event: [u8; 16],
) -> Result<ConditionStore<String>, UseDisposition> {
    prepared_potion_conditions(before, potion.into(), now_us, digest, event, 0)
}

fn prepared_potion_conditions(
    before: &ConditionStore<String>,
    potion: PotionCondition,
    now_us: u64,
    digest: [u8; 32],
    event: [u8; 16],
    mana_shield_capacity: u32,
) -> Result<ConditionStore<String>, UseDisposition> {
    let mut next = before.clone();
    // Crystal potions.lua:21-26: dispel only poison; drinking without poison is legal.
    if potion == PotionCondition::Antidote {
        next.dispel_key(crate::domain::condition::ConflictKey::Element(
            crate::domain::condition::DotElement::Poison,
        ));
        return Ok(next);
    }
    let definition = ConditionDefinition::new(
        potion.key(),
        DEFINITION_REVISION,
        potion.values().ok_or(UseDisposition::Rejected)?,
    )
    .ok_or(UseDisposition::Rejected)?;
    let decision = GameplayDecisionRoot::from_bytes(digest);
    next.apply(
        &definition,
        None,
        ConditionSourceKind::SelfUse,
        &[],
        &ApplicationFacts {
            now: now_us,
            base_speed: 0,
            mana_shield_capacity,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &decision,
            occurrence: DecisionOccurrenceId::from_bytes(event),
        },
    )
    .map_err(|_| UseDisposition::Rejected)?;
    Ok(next)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn use_condition_potion(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        native: &NativeGameplayState,
        inventory: &ItemUseInventory,
        item: &InventoryItem,
        equipped: bool,
        record: &ItemProfileRecord,
        potion: PotionCondition,
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        let flask = if potion == PotionCondition::Antidote {
            flask_plan(
                native,
                inventory,
                item,
                &ReferenceItemField::Known(ReferenceItemTarget {
                    key: POTIONS.flask.to_owned(),
                    revision: "definition-r1".to_owned(),
                }),
            )?
        } else {
            ItemUseFlaskPlan::None
        };
        // A reserved condition may not burn its source without its required flask output.
        if flask == ItemUseFlaskPlan::Missing {
            return Err(UseDisposition::NoRoom);
        }
        if let ItemUseFlaskPlan::Stack {
            item_instance_id, ..
        } = &flask
            && !self
                .states
                .player_trades
                .physical(session, Some(*item_instance_id))
        {
            return Err(UseDisposition::Rejected);
        }
        let request = ItemUseRequest {
            kind: ItemUseKind::Potion,
            command_id: command.command_id,
            content_revision: inventory.content_revision.clone(),
            ruleset_revision: inventory.ruleset_revision.clone(),
            sim_revision: entry_chest::SIM_REVISION.to_owned(),
            transaction_id: crate::operator_files::uuid_v7()
                .map_err(|_| UseDisposition::Rejected)?,
            event_id: crate::operator_files::uuid_v7().map_err(|_| UseDisposition::Rejected)?,
            occurred_at_unix_ms: unix_ms().map_err(|_| UseDisposition::Rejected)?,
            server_build_id: SERVER_BUILD_ID.to_owned(),
            source_item_instance_id: item.item_instance_id,
            source_definition: item.definition.clone(),
            source_quantity_before: item.quantity,
            flask,
        };
        let now = self.owner_now();
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(|_| UseDisposition::Rejected)?;
        if lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
            || runtime.content_pin().server_artifact_digest() != native.source_digest()
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return Err(UseDisposition::Rejected);
        }
        let state = states
            .get(&runtime, actor, session)
            .ok_or(UseDisposition::Rejected)?;
        let facts = state.character_facts();
        if !potion.allows_base_vocation(vocation_name(facts.vocation))
            || (potion == PotionCondition::MagicShield && facts.level < POTIONS.shield_level)
            || !requirements_met(&record.semantics.use_requirements, facts)
        {
            return Err(UseDisposition::RequirementNotMet);
        }
        let expected = state.conditions.clone();
        let mana_shield_capacity =
            potion.mana_shield_capacity(facts.level, facts.magic_level, facts.max_mana);
        let next = prepared_potion_conditions(
            &expected,
            potion,
            now.get(),
            native.source_digest(),
            request.event_id,
            mana_shield_capacity,
        )?;
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: lease.character_id(),
            current_lease_generation: fence.character_lease_generation,
            command: CommandRef::new(
                session,
                CommandId::new(command.command_id).map_err(|_| UseDisposition::Rejected)?,
            ),
            occurrence: SpellOccurrenceBinding {
                id: format!("{}:{}", potion.key(), command.command_id),
                revisions: [
                    request.ruleset_revision.clone(),
                    request.content_revision.clone(),
                    "oteryn:self-item-policy:v1".to_owned(),
                    "crystal:201189f:condition-potions:v1".to_owned(),
                    request.sim_revision.clone(),
                ],
            },
            binding: request.source_definition.revision_ref.as_bytes().to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1_000,
            effects: vec![OwnerCombatEffect {
                target: actor,
                sub_ordinal: 0,
                change: OwnerCombatChange::PlayerConditions {
                    expected: Box::new(expected),
                    next: Box::new(next),
                },
            }],
            deferred: None,
        };
        let mut physical = runtime
            .stage_spell_batch(&batch)
            .map_err(|_| UseDisposition::Rejected)?;
        let player = stage_player_batch(&runtime, &states, &batch, None)
            .map_err(|_| UseDisposition::Rejected)?;
        let application = PreparedConditionPotion::capture(
            &physical,
            &player,
            &request,
            native.source_digest(),
            mana_shield_capacity,
            equipped,
        )
        .map_err(|_| UseDisposition::Rejected)?
        .with_wire_intent(crate::gameplay_transport::connection::original_wire(
            batch.command,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        ));
        states
            .item_uses
            .gate(&runtime, actor, session)
            .ok_or(UseDisposition::Rejected)?
            .start(ItemUseKind::Potion, now.get() / 1_000)?;
        runtime
            .reserve_spell_batch(&mut physical)
            .map_err(|_| UseDisposition::Rejected)?;
        let attempt = PendingConditionPotion {
            fence,
            request,
            application,
            physical,
            player,
        };
        self.retain_consumable(command, fence, super::ConsumableReceipt::ConditionPotion);
        let mut window = permit.open_commit_window(attempt, park);
        // The actual actor is reserved. Cancellation anywhere after this point retains the
        // whole immutable application; only the receipt resolver can prove it uncommitted.
        window.mark_already_committed();
        drop(states);
        drop(runtime);
        #[cfg(test)]
        if take_fault(1) {
            return Err(UseDisposition::Rejected);
        }
        let attempt = window.attempt();
        let result = self.root.commit_condition_potion(
            self.character,
            self.holder,
            fence,
            attempt.request.clone(),
            attempt.application.clone(),
        );
        #[cfg(test)]
        let result = crate::gameplay_transport::command_write::test_use_writer(result);
        let result = result.await;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        match result {
            Ok(_) => {
                #[cfg(test)]
                if take_fault(2) {
                    return Err(UseDisposition::Rejected);
                }
                if runtime.bound_attacker_lease(actor, session) != Ok(lease)
                    || !states.current_cooldown_transport(
                        actor,
                        session,
                        fence.connection_generation.get(),
                    )
                {
                    return Err(UseDisposition::Rejected);
                }
                let checked = check_committed_owner_batch(
                    &runtime,
                    &states,
                    &window.attempt().physical,
                    Some(&window.attempt().player),
                )
                .map_err(|_| UseDisposition::Rejected)?;
                let attempt = window.install();
                let receipt = install_owner_batch(
                    &mut runtime,
                    &mut states,
                    attempt.physical,
                    Some(attempt.player),
                    checked,
                );
                if receipt.applied {
                    states.analyser.supply(
                        actor,
                        receipt.command.game_session_id(),
                        &attempt.request.source_definition,
                        1,
                    );
                }
                if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
                    gate.settle(command.command_id, UseDisposition::Committed, &[]);
                    gate.last_utterance = Some(utterance(potion));
                }
                self.complete_consumable(command, UseDisposition::Committed);
                Ok(UseDisposition::Committed)
            }
            Err(ref error) if super::drome_cube::item_use_commit_unknown(error) => {
                crate::gameplay_transport::command_write::record_unresolved();
                Err(UseDisposition::Rejected)
            }
            Err(error) => {
                let disposition = if matches!(error, ItemUseError::StaleState) {
                    UseDisposition::StaleState
                } else {
                    UseDisposition::Rejected
                };
                runtime
                    .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                    .map_err(|_| UseDisposition::Rejected)?;
                window.release();
                if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
                    gate.settle(command.command_id, disposition, &[]);
                }
                if let ItemUseError::Unavailable(error) = &error {
                    crate::gameplay_transport::command_write::record_use_error(error);
                }
                self.complete_consumable(command, disposition);
                Err(disposition)
            }
        }
    }

    pub(in crate::gameplay_transport) async fn resolve_condition_potion_attempt(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingConditionPotion,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        let mut window = permit.open_commit_window(attempt, park);
        window.mark_already_committed();
        let original = window.attempt().fence;
        let command = window.attempt().physical.batch().command;
        let attempt = window.attempt();
        let probe = self
            .root
            .resolve_condition_potion(
                self.character,
                self.holder,
                original,
                attempt.request.clone(),
                attempt.application.clone(),
                None,
            )
            .await;
        let result = match probe {
            // An exact receipt succeeded without checking the current session.
            // An absent command may need the successor's writer fence to prove
            // that the original transaction rolled back.
            Err(ItemUseError::AuthorityRejected) => {
                let (current, _) =
                    crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                        self.root.clone(),
                    )
                    .current_session_at(original.game_session_id)
                    .await?;
                let fresh = crate::gameplay_transport::item_fence_of(current)
                    .ok_or(DurabilityError::Unavailable)?;
                let mut expected = original;
                expected.connection_generation = fresh.connection_generation;
                if fresh != expected || fresh == original {
                    return Err(DurabilityError::InvalidStoredState);
                }
                self.root
                    .resolve_condition_potion(
                        self.character,
                        self.holder,
                        fresh,
                        attempt.request.clone(),
                        attempt.application.clone(),
                        Some(original.connection_generation),
                    )
                    .await
            }
            terminal => terminal,
        };
        let committed = match result {
            Ok(committed) => committed,
            Err(ItemUseError::Unavailable(error)) => return Err(error),
            Err(_) => return Err(DurabilityError::InvalidStoredState),
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let actor = window.attempt().physical.batch().caster;
        let potion =
            PotionCondition::from_key(&window.attempt().request.source_definition.production_key);
        let disposition = if committed {
            let Ok(checked) = check_committed_owner_batch(
                &runtime,
                &states,
                &window.attempt().physical,
                Some(&window.attempt().player),
            ) else {
                return Err(DurabilityError::InvalidStoredState);
            };
            let attempt = window.install();
            let receipt = install_owner_batch(
                &mut runtime,
                &mut states,
                attempt.physical,
                Some(attempt.player),
                checked,
            );
            if receipt.applied {
                states.analyser.supply(
                    actor,
                    receipt.command.game_session_id(),
                    &attempt.request.source_definition,
                    1,
                );
            }
            UseDisposition::Committed
        } else {
            if runtime
                .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                .is_err()
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            window.release();
            UseDisposition::Rejected
        };
        if let Some(gate) = states
            .item_uses
            .gate(&runtime, actor, original.game_session_id)
        {
            gate.settle(command.command_id().get(), disposition, &[]);
            if disposition == UseDisposition::Committed {
                gate.last_utterance = potion.map(utterance);
            }
        }
        Ok(())
    }
}

pub(in crate::gameplay_transport) fn utterance(
    potion: PotionCondition,
) -> oteryn_protocol_oteryn::world_object::PotionUtterance {
    use oteryn_gameplay_progression::condition_potions::ConditionPotion;
    use oteryn_protocol_oteryn::world_object::PotionUtterance;
    match potion {
        PotionCondition::Antidote | PotionCondition::MagicShield => PotionUtterance::Restore,
        PotionCondition::Skill(ConditionPotion::Berserk) => PotionUtterance::Berserk,
        PotionCondition::Skill(ConditionPotion::Mastermind) => PotionUtterance::Mastermind,
        PotionCondition::Skill(ConditionPotion::Bullseye) => PotionUtterance::Bullseye,
        PotionCondition::Skill(ConditionPotion::Transcendence) => PotionUtterance::Transcendence,
    }
}

#[cfg(test)]
static FAULT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
#[cfg(test)]
pub(in crate::gameplay_transport) fn inject_fault(point: u8) {
    FAULT.store(point, std::sync::atomic::Ordering::SeqCst);
}
#[cfg(test)]
fn take_fault(point: u8) -> bool {
    FAULT
        .compare_exchange(
            point,
            0,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_ok()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "condition_potions_tests.rs"]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PotionsContent {
    flask: &'static str,
    shield_level: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static POTIONS: std::sync::LazyLock<PotionsContent> = std::sync::LazyLock::new(|| {
    let content: PotionsContent = serde_json::from_str(include_str!(
        "../../../../../content/items/condition-potion-use.json"
    ))
    .expect("invalid items/condition-potion-use content");

    content
});

#[test]
fn load_potions_content() {
    assert!(!POTIONS.flask.is_empty());
}

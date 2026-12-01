//! Dispatch-owned ranged shot transaction, recovery and training.
use super::drain::SelectedSwing;
use super::*;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_attack::ranged::ShotRefusal;
use oteryn_gameplay_dispatch_attack::ranged::{
    Consumption, MISS_OFFSETS, area_candidates, missile_can_land,
};
pub use oteryn_gameplay_dispatch_attack::ranged::{
    RangedDamage, RangedLoadout, ScriptedArrow, ShotImpact, analyser_element,
    apply_creature_poison, creature_damage, element_key, immune, loadout,
    native_health_primary_components, poison_definition,
};

// The miss tile may move by one cell. Prepare native health metadata for
// every possible blast target before the combat owner takes the real swing.
pub(super) fn possible_area_targets(
    entry: &ActorAttack,
    selected: &SelectedSwing,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    let Some(arrow @ (ScriptedArrow::Burst | ScriptedArrow::Diamond)) = selected
        .weapon
        .ranged
        .as_ref()
        .and_then(|ranged| ranged.scripted_arrow())
    else {
        return Vec::new();
    };
    let Ok(center) = runtime.read_actor_position(selected.target) else {
        return Vec::new();
    };
    area_candidates(
        (entry.actor, entry.session),
        runtime,
        room,
        center.position(),
        arrow.radius() + 1,
        now,
    )
    .into_iter()
    .map(|(actor, _)| actor)
    .collect()
}

fn cost_binding(
    before: &crate::spell::cast::PlayerSpellState,
    after: &crate::spell::cast::PlayerSpellState,
) -> crate::durability::spell_items_abi::CastCostBinding {
    use sha2::{Digest, Sha256};
    let digest = |state: &crate::spell::cast::PlayerSpellState| -> [u8; 32] {
        Sha256::new()
            .chain_update(b"oteryn:ranged-cost:v1")
            .chain_update(state.revision().to_be_bytes())
            .chain_update(format!("{:?}", state.vitals()))
            .finalize()
            .into()
    };
    let a = before.vitals();
    let b = after.vitals();
    crate::durability::spell_items_abi::CastCostBinding {
        vitals_revision_before: before.revision(),
        vitals_revision_after: after.revision(),
        mana_before: a.mana,
        mana_after: b.mana,
        soul_before: a.soul,
        soul_after: b.soul,
        cooldowns_before: before.source_cooldown_deadlines(),
        cooldowns_after: after.source_cooldown_deadlines(),
        caster_digest_before: digest(before),
        caster_digest_after: digest(after),
    }
}

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::{
    SourceCasterOrigin, SpellFieldOrigin, SpellItemOperation, SpellItemTransactionRequest,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::actor_spell::{ChannelSpellStates, native_combat_cast};
use crate::spell::cast::PlayerSpellState;

#[derive(Debug, Clone)]
pub(in crate::gameplay_transport) struct PendingShot {
    actor: ExactActorRef,
    session: GameSessionId,
    fence: CurrentCharacterItemFence,
    before: PlayerSpellState,
    paid: PlayerSpellState,
    request: SpellItemTransactionRequest,
    impact: ShotImpact,
}

#[cfg(test)]
thread_local! {
    static LOSE_SHOT_ACK: std::cell::Cell<Option<GameSessionId>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn lose_shot_ack_for(session: GameSessionId) {
    LOSE_SHOT_ACK.with(|fault| fault.set(Some(session)));
}

fn park(attempt: PendingShot) -> Box<dyn std::any::Any + Send> {
    Box::new(native_combat_cast::UnresolvedSpellCommit::Ranged(Box::new(
        attempt,
    )))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pay_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        entry: &mut ActorAttack,
        selected: &super::drain::SelectedSwing,
    ) -> Option<ShotImpact> {
        let attempt = self
            .prepare_ranged_shot(
                permit, runtime, states, objects, room, content, entry, selected,
            )
            .await?;
        if attempt.request.operations.is_empty() {
            return states
                .commit(runtime, attempt.actor, attempt.session, attempt.paid)
                .then_some(attempt.impact);
        }
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        match self
            .root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                a.fence,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await
        {
            Ok(_) => {
                #[cfg(test)]
                if LOSE_SHOT_ACK.with(|fault| {
                    if fault.get() != Some(a.session) {
                        return false;
                    }
                    fault.set(None);
                    true
                }) {
                    window.park();
                    return None;
                }
                let attempt = window.install();
                states.analyser.supplies(
                    attempt.actor,
                    attempt.session,
                    &attempt.request.operations,
                );
                if !states.commit(runtime, attempt.actor, attempt.session, attempt.paid) {
                    return None;
                }
                entry.weapon = None;
                Some(attempt.impact)
            }
            Err(_) => {
                if !window.commit_called() {
                    window.release();
                }
                // An unknown commit parks the entire attempt through the existing lane.
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_ranged_shot(
        &self,
        permit: &SpellLanePermit,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        entry: &ActorAttack,
        selected: &super::drain::SelectedSwing,
    ) -> Option<PendingShot> {
        let ranged = selected.weapon.ranged.as_ref()?;
        let before = states.get(runtime, entry.actor, entry.session)?.clone();
        let paid = before.after_weapon_shot(ranged.mana(), selected.swing.at.get())?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(entry.session)
                .await
                .ok()?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current)?;
        let lease = runtime
            .borrow_exact_actor_commit()
            .bound_attacker_lease(entry.actor, selected.swing.lineage)
            .ok()?;
        if fence.character_id.as_bytes() != lease.character_id().as_bytes()
            || fence.character_lease_generation != lease.generation()
        {
            return None;
        }
        let from = runtime.read_actor_position(entry.actor).ok()?.position();
        let to = runtime
            .read_actor_position(selected.target)
            .ok()?
            .position();
        let root = GameplayDecisionRoot::from_bytes(content.source_digest());
        let area = match ranged.scripted_arrow() {
            Some(arrow @ (ScriptedArrow::Burst | ScriptedArrow::Diamond)) => {
                let offence = super::equipped_offence::attacker_offence(
                    states,
                    runtime,
                    entry.actor,
                    entry.session,
                );
                Some((
                    arrow,
                    ranged.hits_target(
                        (entry.actor, selected.swing.lineage, selected.ordinal),
                        (selected.skills.attack, selected.character_facts.level),
                        from,
                        to,
                        &root,
                        &offence,
                    )?,
                ))
            }
            _ => None,
        };
        let pass = self.root.try_issue_semantic_pass().ok()?;
        let mut context = (self, permit, &*runtime, objects, room, content, entry);
        let equipment = ranged.equipment.clone();
        let projectile = if runtime.is_tibiadrome(entry.actor)
            && ranged
                .projectile
                .as_ref()
                .is_some_and(|p| p.item_instance_id != ranged.weapon.item_instance_id)
        {
            None
        } else {
            match ranged.consumption {
                Consumption::Always => ranged.projectile.clone(),
                Consumption::Never => None,
                Consumption::Break(chance) => {
                    let root = GameplayDecisionRoot::from_bytes(content.source_digest());
                    let draw = swing_draw(
                        &root,
                        entry.actor,
                        selected.swing.lineage,
                        selected.ordinal,
                        b"break",
                        "attack.break",
                        0,
                        99,
                    )?;
                    if i64::from(chance) > draw {
                        ranged.projectile.clone()
                    } else {
                        None
                    }
                }
            }
        };
        let command = selected.swing.lineage;
        let (ordinal, now) = (selected.ordinal, selected.swing.at);
        let (operations, impact) = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    use crate::durability::DurabilityError;
                    use crate::durability::character_equipment as equipment_owner;
                    use crate::durability::native_world_items::{
                        QualifiedItemDefinition, SpellGroundTarget,
                    };
                    let (owner, permit, runtime, objects, room, content, entry) = context;
                    let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = items::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        content.source_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let actual = equipment_owner::read_current_equipment_in_transaction(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        content.source_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if actual != equipment {
                        return Err(DurabilityError::Unavailable);
                    }
                    let pos = |p: MovementLocalPosition| crate::spell::chain::TilePosition {
                        x: p.x,
                        y: p.y,
                        floor: p.floor,
                    };
                    for (cell, exempt) in native_combat_cast::sight_steps(pos(from), pos(to))
                        .map_err(|_| DurabilityError::Unavailable)?
                    {
                        if !exempt
                            && native_combat_cast::read_tile(
                                &mut tx, &authority, room, runtime, objects, cell,
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?
                            .projectile
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                    }
                    let impact = if let Some((arrow, hit)) = area {
                        if arrow == ScriptedArrow::Burst
                            && crate::durability::pvp_live::read_expert_pvp_context_in_transaction(
                                &mut tx, owner.root, &authority,
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?
                            .1
                        {
                            // weapons.cpp:327,391: a false onUseWeapon still spends one.
                            ShotImpact::Refused
                        } else {
                            let center =
                                if hit || from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= 1 {
                                    to
                                } else {
                                    let mut landings = Vec::new();
                                    for (dx, dy) in MISS_OFFSETS {
                                        let (Some(x), Some(y)) =
                                            (to.x.checked_add(dx), to.y.checked_add(dy))
                                        else {
                                            continue;
                                        };
                                        let candidate = MovementLocalPosition { x, y, ..to };
                                        let tile = native_combat_cast::read_projectile_tile(
                                            &mut tx,
                                            &authority,
                                            room,
                                            runtime,
                                            objects,
                                            pos(candidate),
                                        )
                                        .await
                                        .map_err(|_| DurabilityError::Unavailable)?;
                                        if missile_can_land(tile) {
                                            landings.push(candidate);
                                        }
                                    }
                                    if landings.is_empty() {
                                        to
                                    } else {
                                        let pick = swing_draw(
                                            &root,
                                            entry.actor,
                                            command,
                                            ordinal,
                                            b"miss-tile",
                                            "attack.miss-tile",
                                            0,
                                            landings.len() as i64 - 1,
                                        )
                                        .and_then(|index| usize::try_from(index).ok())
                                        .ok_or(DurabilityError::Unavailable)?;
                                        landings[pick]
                                    }
                                };
                            // Crystal AreaCombat::getList evaluates sight from the cell
                            // immediately toward the caster from the impact center.
                            let (dx, dy) = (from.x - center.x, from.y - center.y);
                            let sight_origin = MovementLocalPosition {
                                x: center.x + if dx.abs() >= dy.abs() { dx.signum() } else { 0 },
                                y: center.y + if dy.abs() >= dx.abs() { dy.signum() } else { 0 },
                                ..center
                            };
                            let mut targets = Vec::new();
                            'targets: for (actor, at) in area_candidates(
                                (entry.actor, entry.session),
                                runtime,
                                room,
                                center,
                                arrow.radius(),
                                now,
                            ) {
                                if !arrow.affects(center, at) {
                                    continue;
                                }
                                let Some((tile, _)) = native_combat_cast::read_projectile_tile(
                                    &mut tx,
                                    &authority,
                                    room,
                                    runtime,
                                    objects,
                                    pos(at),
                                )
                                .await
                                .map_err(|_| DurabilityError::Unavailable)?
                                else {
                                    continue;
                                };
                                if !tile.present
                                    || tile.projectile
                                    || tile.protection
                                    || tile.floor_change
                                {
                                    continue;
                                }
                                for (step, exempt) in
                                    native_combat_cast::sight_steps(pos(sight_origin), pos(at))
                                        .map_err(|_| DurabilityError::Unavailable)?
                                {
                                    if !exempt
                                        && native_combat_cast::read_projectile_tile(
                                            &mut tx, &authority, room, runtime, objects, step,
                                        )
                                        .await
                                        .map_err(|_| DurabilityError::Unavailable)?
                                        .is_none_or(|(tile, _)| tile.projectile)
                                    {
                                        continue 'targets;
                                    }
                                }
                                targets.push(actor);
                            }
                            ShotImpact::Area(targets)
                        }
                    } else {
                        ShotImpact::Ordinary
                    };
                    let mut operations = Vec::new();
                    if let Some(projectile) = projectile {
                        let policy = content
                            .item_policy(
                                &projectile.definition.production_key,
                                &projectile.definition.revision_ref,
                            )
                            .ok_or(DurabilityError::Unavailable)?;
                        let qualified = QualifiedItemDefinition::from_native_policy(policy)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let placement =
                            SpellGroundTarget::for_native_tile_read(room, runtime, from)
                                .map_err(|_| DurabilityError::Unavailable)?
                                .placement(Vec::new());
                        let source = items::prepare_inventory_consumption_in_transaction(
                            &mut tx,
                            &authority,
                            &qualified,
                            1,
                            Some(projectile.item_instance_id),
                            &placement,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                        let (_, remaining) = oteryn_gameplay_items::quick_loot::consume_one(
                            oteryn_gameplay_items::quick_loot::Ammunition {
                                key: projectile.item_instance_id,
                                kind: (),
                                quantity: projectile.quantity,
                            },
                        )
                        .ok_or(DurabilityError::Unavailable)?;
                        if source.state_revision != projectile.state_revision
                            || source.quantity_after != remaining
                            || source.quantity_before != projectile.quantity
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        operations.push(SpellItemOperation::ConsumeInventory(source));
                    }
                    Ok((operations, impact))
                })
            })
            .await
            .ok()?;
        Some(PendingShot {
            actor: entry.actor,
            session: entry.session,
            fence,
            request: SpellItemTransactionRequest {
                swing_ordinal: Some(selected.ordinal),
                command,
                spell: ranged.weapon.definition.clone(),
                catalog_digest: content.source_digest(),
                transaction_id: crate::operator_files::uuid_v7().ok()?,
                event_id: crate::operator_files::uuid_v7().ok()?,
                cost: cost_binding(&before, &paid),
                caster_origin: Some(SourceCasterOrigin {
                    actor: entry.actor,
                    character_lease_generation: fence.character_lease_generation,
                }),
                operations,
                companion: None,
                direct_companion: None,
            },
            before,
            paid,
            impact,
        })
    }

    pub(in crate::gameplay_transport) async fn resolve_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingShot,
    ) {
        // The lane owns the attempt before either lock is awaited, including cancellation.
        let mut window = permit.open_commit_window(attempt, park);
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let a = window.attempt().clone();
        let same = states
            .get(&runtime, a.actor, a.session)
            .is_some_and(|state| {
                state.revision() == a.before.revision() && state.vitals() == a.before.vitals()
            });
        if !same {
            window.park();
            return;
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(a.session)
                .await
                .ok()
                .and_then(|(current, _)| crate::gameplay_transport::item_fence_of(current));
        let Some(fresh) = current else {
            window.park();
            return;
        };
        if fresh != a.fence {
            // Only the admission journal may advance a retained same-session connection.
            // A lease, session or scope replacement cannot acquire this old shot.
            let mut expected = a.fence;
            expected.connection_generation = fresh.connection_generation;
            if expected != fresh {
                window.park();
                return;
            }
            let Ok(character) = self
                .root
                .read_current_character(self.character, a.fence.character_id)
                .await
            else {
                window.park();
                return;
            };
            let original =
                crate::durability::character_progression::CurrentCharacterGameplayFence {
                    character_id: a.fence.character_id,
                    game_session_id: a.fence.game_session_id,
                    connection_generation: a.fence.connection_generation,
                    character_lease_generation: a.fence.character_lease_generation,
                    runtime_scope: a.fence.runtime_scope,
                    scope_ownership_generation: a.fence.scope_ownership_generation,
                    expected_character_revision: character.revision,
                };
            let Ok(pass) = self.root.try_issue_semantic_pass() else {
                window.park();
                return;
            };
            let mut context = (self, window.permit());
            let command = a.request.command;
            let digest = a.request.catalog_digest;
            let proof = pass.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
                let (owner, permit) = context;
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(&mut tx, permit, owner.root, owner.character, owner.holder, &fresh, command, digest).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(&mut tx, &authority, &original, &fresh).await
            })).await;
            if !matches!(proof, Ok(Some(proof)) if proof.matches(a.fence.connection_generation, fresh.connection_generation,
                command, fresh.character_id, fresh.character_lease_generation, fresh.runtime_scope, fresh.scope_ownership_generation.get()))
            {
                window.park();
                return;
            }
            window.attempt_mut().fence = fresh;
        }
        let result = self
            .root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                fresh,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await;
        if result.is_err() {
            window.park();
            return;
        }
        let mut attack = self.states.attack.lock().await;
        let attempt = window.install();
        states
            .analyser
            .supplies(attempt.actor, attempt.session, &attempt.request.operations);
        // Receipt reconciliation releases the item reservation. It never delivers a late hit.
        if states.commit(&runtime, attempt.actor, attempt.session, attempt.paid)
            && let Some(index) = attack.index(attempt.actor, attempt.session)
        {
            let entry = &mut attack.entries[index];
            entry.weapon = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn train_distance(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    entry: &ActorAttack,
    hit: Option<oteryn_gameplay_progression::hit_training::HitBlock>,
    now: SemanticTimeMicros,
    trained: &mut super::skill_training::TrainingDue,
) {
    super::skill_training::train_hit(
        states,
        runtime,
        content.training_formula(),
        entry.actor,
        entry.session,
        oteryn_gameplay_progression::hit_training::SkillFamily::Distance,
        now.get(),
        |hits| hits.distance_shot(hit),
        trained,
    );
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn park_committed_ranged_shot_for_test(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        let mut permit = self.spell_lane_permit().await.ok_or("lane")?;
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let index = attack.index(actor, session).ok_or("attack entry")?;
        let entry = &mut attack.entries[index];
        let content = self
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or("content")?;
        let room = self.rooms().gate_auto_attack().ok_or("room")?;
        let constants = AttackConstants::checked_in().ok_or("constants")?;
        let selected = super::drain::select_swing(
            entry,
            &runtime,
            &states,
            room,
            content.source_digest(),
            self.owner_now(),
            constants,
        )
        .ok_or("selected")?;
        let attempt = self
            .prepare_ranged_shot(
                &permit,
                &mut runtime,
                &states,
                &objects,
                room,
                content,
                entry,
                &selected,
            )
            .await
            .ok_or("prepared")?;
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        self.root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                a.fence,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await
            .map_err(|_| "commit")?;
        let attempt = window.install();
        // Lose the acknowledgement before installing runtime state. The ordinary next pass
        // must reconcile the exact receipt, without another unit, hit or training credit.
        permit.open_commit_window(attempt, park).park();
        Ok(())
    }
}

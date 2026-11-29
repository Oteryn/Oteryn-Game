//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
    attack::HitModifiers,
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, MovementLocalPosition, StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

pub(super) const POISON_ARROW_CONDITION: &str = "oteryn:weapon.poison_arrow";

pub(super) fn is_poison_arrow(
    provenance: &oteryn_gameplay_foundation::foundation::condition::ConditionProvenance<String>,
) -> bool {
    provenance.source_kind == crate::foundation::ConditionSourceKind::Player
        && provenance.definition_key == POISON_ARROW_CONDITION
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn legal_player(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    actor: ExactActorRef,
    target: ExactActorRef,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    let facts = legal_player_at(
        tx, root, authority, runtime, states, room, objects, actor, target, modes, None,
    )
    .await?;
    // Ordinary spell targets still use the unarmoured qualification boundary.
    if !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
        .await
        .map_err(|_| SpellCastDisposition::TargetIllegal)?
    {
        super::operator_event(
            "event=pvp_target_refused reason=spell_target_equipped_or_equipment_state_missing",
        );
        return Err(SpellCastDisposition::TargetIllegal);
    }
    Ok(facts)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn legal_player_field(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    actor: ExactActorRef,
    target: ExactActorRef,
    destination: crate::foundation::MovementLocalPosition,
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    // Fields bypass secure mode, but retain current World, protection, relation,
    // skull, tile, equipment and identity qualification on every application.
    let policy = crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
        tx,
        root,
        authority.runtime_scope(),
        authority.scope_generation(),
    )
    .await
    .map_err(|_| SpellCastDisposition::TargetIllegal)?
    .ok_or(SpellCastDisposition::TargetIllegal)?;
    let level = policy.bind(tx).protection_level();
    if states
        .get(runtime, actor, authority.game_session_id())
        .is_none_or(|state| state.character_facts().level < level)
        || states
            .actors
            .iter()
            .find(|(candidate, _, _)| *candidate == target)
            .is_none_or(|(_, _, state)| state.character_facts().level < level)
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    legal_player_at(
        tx,
        root,
        authority,
        runtime,
        states,
        room,
        objects,
        actor,
        target,
        oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
            modes: oteryn_protocol_oteryn::attack::FightModes {
                secure: false,
                ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
            },
            expert: oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist,
        },
        Some(destination),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn legal_player_at(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    actor: ExactActorRef,
    target: ExactActorRef,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    field_destination: Option<crate::foundation::MovementLocalPosition>,
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    let reject = |reason: &str| {
        super::operator_event(&format!("event=pvp_target_refused reason={reason}"));
        SpellCastDisposition::TargetIllegal
    };
    if runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
        || runtime.actor_staff_visibility(target).is_ok_and(|f| f.0)
    {
        return Err(reject("staff_visibility"));
    }
    if runtime.is_tibiadrome(actor) || runtime.is_tibiadrome(target) {
        return Err(reject("tibiadrome"));
    }
    let source = states
        .get(runtime, actor, authority.game_session_id())
        .ok_or_else(|| reject("missing_player_state"))?;
    let (_, session, state) = states
        .actors
        .iter()
        .find(|(a, s, _)| *a == target && states.get(runtime, *a, *s).is_some())
        .ok_or_else(|| reject("missing_player_state"))?;
    if actor == target
        || states.is_dead(actor)
        || states.is_dead(target)
        || state.vitals().health == 0
    {
        return Err(reject("invalid_player_target"));
    }
    let from = runtime
        .read_actor_position(actor)
        .map_err(|_| reject("attacker_position"))?
        .position();
    let to = field_destination.unwrap_or(
        runtime
            .read_actor_position(target)
            .map_err(|_| reject("target_position"))?
            .position(),
    );
    if field_destination.is_none() && !super::attack::sees(from, to) {
        return Err(reject("target_not_visible"));
    }
    let source_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, from,
    )
    .await
    .map_err(|_| reject("attacker_tile"))?;
    let target_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, to,
    )
    .await
    .map_err(|_| reject("target_tile"))?;
    let facts = storage::read_live_pvp_in_transaction(
        tx, root, authority, runtime, actor, target, *session,
    )
    .await
    .map_err(|_| reject("live_pvp_facts"))?;
    let a = PvpActor {
        level: source.character_facts().level,
        in_protection_zone: source_tile.protection_zone(),
        on_no_pvp_tile: source_tile.no_pvp_zone(),
        post_login_immune: facts.post_login_immune,
        black_skull: facts.actor_black,
        secure_mode: modes.modes.secure,
        // Field contact is incidental damage, independent of the caster's fight modes.
        // The common legality check still enforces black-skull and relation rules.
        expert_mode: if field_destination.is_some() {
            oteryn_gameplay_combat_rules::pvp::ExpertMode::RedFist
        } else {
            // A newly committed black skull removes Red Fist before its state refresh.
            super::pvp_expert::effective_mode(modes.expert, facts.actor_black)
        },
    };
    let t = PvpTarget {
        level: state.character_facts().level,
        in_protection_zone: target_tile.protection_zone(),
        on_no_pvp_tile: target_tile.no_pvp_zone(),
        marked: facts.marked,
    };
    check_pvp_legality(facts.world, &a, &t, &facts.relation)
        .map_err(|reason| reject(&format!("{reason:?}")))?;
    Ok(facts)
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
    modifiers: HitModifiers,
    impact_position: Option<MovementLocalPosition>,
    ordinal: u16,
    binding: [u8; 32],
}
fn park(hit: PendingPvpHit) -> Box<dyn std::any::Any + Send> {
    Box::new(super::actor_spell::native_combat_cast::UnresolvedSpellCommit::Pvp(Box::new(hit)))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_selection_allowed(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: Option<&QualifiedNativeEntryRoom>,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> bool {
        let Some(named) = target else { return true };
        let visible = runtime.visible_entities();
        let Some(player) = visible.players.iter().find(|p| {
            p.actor.placement_identity() == named.identity && p.generation == named.generation
        }) else {
            return true;
        };
        if player.actor == actor {
            return true;
        }
        let Some(room) = room else {
            return false;
        };
        let modes = self.states.attack.lock().await.expert_modes(actor, session);
        let Ok(id) = crate::foundation::CommandId::new(command_id) else {
            return false;
        };
        let objects = self.door.lock().await;
        self.pvp_target_legal(
            permit,
            runtime,
            states,
            room,
            &objects,
            actor,
            player.actor,
            CommandRef::new(session, id),
            modes,
        )
        .await
        .is_ok_and(|result| result.is_some())
    }

    /// A source-fenced transaction is also used for target selection: no receipt or damage there.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_target_legal(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        target: ExactActorRef,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<Option<bool>, DurabilityError> {
        let Some(fence) = self
            .current_quest_fence_durable(command.game_session_id())
            .await?
        else {
            return Ok(None);
        };
        let pass = self.root.try_issue_semantic_pass()?;
        let mut context = (self, runtime, states, objects);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, runtime, states, objects) = ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence.item_fence(),
                    command,
                    runtime.content_pin().server_artifact_digest(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let result = legal_player_at(
                    &mut tx, owner.root, &authority, runtime, states, room, objects, actor, target,
                    modes, None,
                )
                .await
                .ok()
                .map(|f| f.target_black);
                tx.rollback().await?;
                Ok(result)
            })
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_swing(
        &self,
        permit: &mut SpellLanePermit,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        batch: OwnerCombatBatch,
        ordinal: u16,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        expected_black: bool,
        damage: crate::spell::cast::PreparedWheelAttackHit,
        condition: Option<(
            crate::foundation::ConditionDefinition,
            oteryn_simulation_determinism::DecisionOccurrenceId,
        )>,
        modifiers: HitModifiers,
    ) -> Result<bool, DurabilityError> {
        let Some(effect) = batch.effects.first() else {
            return Ok(false);
        };
        let target = effect.target;
        let Some((_, target_session, _)) = states.actors.iter().find(|(a, _, _)| *a == target)
        else {
            return Ok(false);
        };
        let Ok(lease) = runtime.bound_attacker_lease(target, *target_session) else {
            return Ok(false);
        };
        // A busy holder happens before there is a physical reservation or an unresolved write.
        // Leave the target held so its next due swing can ask again.
        #[cfg(test)]
        if faults::take(faults::Point::SwingHolderBusy) {
            return Err(DurabilityError::RootUnavailable);
        }
        let Some(fence) = self
            .current_quest_fence_durable(batch.command.game_session_id())
            .await?
        else {
            return Ok(false);
        };
        let pass = self.root.try_issue_semantic_pass()?;
        let target_character = *lease.character_id().as_bytes();
        let effect_ordinal = effect.sub_ordinal;
        let Ok(mut physical) = runtime.stage_pvp_swing_batch(&batch, ordinal) else {
            return Ok(false);
        };
        if !physical.will_apply() {
            return Ok(false);
        }
        let Ok(mut player) =
            super::actor_spell::stage_player_batch_with_attack(runtime, states, &batch, &damage)
        else {
            return Ok(false);
        };
        if let Some((definition, occurrence)) = &condition {
            player.stage_pvp_hit_condition(
                runtime.content_pin().server_artifact_digest(),
                target,
                definition,
                *occurrence,
            );
        }
        if states.deaths.try_reserve(batch.effects.len()).is_err()
            || states.pvp_locks.try_reserve(2).is_err()
            || runtime.reserve_spell_batch(&mut physical).is_err()
        {
            return Ok(false);
        }
        let mut binding = Sha256::new();
        binding.update(format!("{batch:?}").as_bytes());
        if let Some((definition, occurrence)) = condition {
            binding.update(format!("{definition:?}{occurrence:?}").as_bytes());
        }
        let binding = binding.finalize().into();
        let hit = PendingPvpHit {
            batch,
            physical,
            player,
            target_character,
            modifiers,
            impact_position: runtime
                .read_actor_position(target)
                .ok()
                .map(|at| at.position()),
            ordinal,
            binding,
        };
        let mut window = permit.open_commit_window(hit, park);
        // Even cancellation before COMMIT retains enough state to prove rollback and release.
        window.mark_already_committed();
        let mut context = (self, &mut *runtime, &mut *states, objects, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, runtime, states, objects, window) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let hit = window.attempt();
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        window.permit(),
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        hit.batch.command,
                        runtime.content_pin().server_artifact_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let facts = legal_player_at(
                        &mut tx,
                        owner.root,
                        &authority,
                        runtime,
                        states,
                        room,
                        objects,
                        hit.batch.caster,
                        target,
                        modes,
                        None,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if facts.target_black != expected_black {
                        return Err(DurabilityError::Unavailable);
                    }
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    let target_session = states
                        .actors
                        .iter()
                        .find(|(a, _, _)| *a == target)
                        .ok_or(DurabilityError::Unavailable)?
                        .1;
                    window.attempt_mut().player.pvp_locks = vec![
                        (
                            source,
                            source_session,
                            !facts.relation.target_aggressor_of_actor,
                        ),
                        (target, target_session, false),
                    ];
                    let hit = window.attempt();
                    check_owner_batch(runtime, states, &hit.physical, Some(&hit.player))
                        .map_err(|_| DurabilityError::Unavailable)?;
                    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
                    let damage = hit
                        .player
                        .health_receipt(target, effect_ordinal)
                        .ok_or(DurabilityError::Unavailable)?;
                    let damage = u32::try_from(damage.health_before - damage.health_after)
                        .map_err(|_| DurabilityError::Unavailable)?;
                    storage::record_live_pvp_harm_in_transaction(
                        &mut tx,
                        &authority,
                        &facts,
                        ordinal,
                        hit.binding,
                        damage,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    #[cfg(test)]
                    if faults::take(faults::Point::BeforeCommit) {
                        return Err(DurabilityError::Unavailable);
                    }
                    storage::commit_live_pvp_transaction(tx, deadline, window).await?;
                    Ok(())
                })
            })
            .await;
        if result.is_err() {
            return Ok(false);
        }
        #[cfg(test)]
        if faults::take(faults::Point::AfterCommit) {
            return Ok(false);
        }
        let Ok(checked) = check_owner_batch(
            runtime,
            states,
            &window.attempt().physical,
            Some(&window.attempt().player),
        ) else {
            return Ok(false);
        };
        let hit = window.install();
        Ok(self.install_pvp_hit(runtime, states, hit, checked))
    }

    pub(super) async fn resolve_pvp_hit(&self, permit: &mut SpellLanePermit, hit: PendingPvpHit) {
        let mut window = permit.open_commit_window(hit, park);
        window.mark_already_committed();
        let command = window.attempt().batch.command;
        let Ok(Some(fence)) = self.current_quest_fence(command.game_session_id()).await else {
            return;
        };
        let Ok(pass) = self.root.try_issue_semantic_pass() else {
            return;
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let mut context = (self, &mut *runtime, &mut *states, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, runtime, _, window) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let hit = window.attempt();
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        window.permit(),
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        runtime.content_pin().server_artifact_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let committed = storage::live_pvp_receipt_matches_in_transaction(
                        &mut tx,
                        &authority,
                        hit.ordinal,
                        hit.target_character,
                        hit.binding,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    tx.rollback().await?;
                    Ok(committed)
                })
            })
            .await;
        match result {
            Ok(true) => {
                let Ok(checked) = check_owner_batch(
                    &runtime,
                    &states,
                    &window.attempt().physical,
                    Some(&window.attempt().player),
                ) else {
                    return;
                };
                let hit = window.install();
                self.install_pvp_hit(&mut runtime, &mut states, hit, checked);
            }
            Ok(false) => {
                if runtime
                    .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                    .is_ok()
                {
                    window.release();
                }
            }
            Err(_) => {}
        }
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    fn install_pvp_hit(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        hit: PendingPvpHit,
        checked: super::actor_spell::CheckedOwnerBatch,
    ) -> bool {
        let applied =
            install_owner_batch(runtime, states, hit.physical, Some(hit.player), checked).applied;
        if applied
            && let Some(effect) = hit.batch.effects.first()
            && matches!(effect.change, crate::spell::combat_batch::OwnerCombatChange::Damage { magnitude, .. } if magnitude > 0)
        {
            self.publish_hit_modifiers(
                runtime,
                states,
                (hit.batch.caster, hit.batch.command.game_session_id()),
                (effect.target, hit.impact_position),
                &hit.batch.occurrence.id,
                hit.modifiers,
            );
        }
        applied
    }
}

/// Native spells write harm in their existing cost/training SQL transaction.
#[allow(clippy::too_many_arguments)]
pub(super) async fn record_spell_harm(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    batch: &OwnerCombatBatch,
    player: &mut PlayerBatchPreflight,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    field_cast: bool,
) -> Result<(), SpellCastDisposition> {
    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
    let mut pvp_locks = Vec::new();
    if field_cast {
        // The Item writer persists this block with the creating receipt. Cache
        // it in that same retained installation, including after an unknown
        // COMMIT, so disconnect handling cannot release the caster early.
        pvp_locks.push((batch.caster, batch.command.game_session_id(), true));
    }
    for effect in &batch.effects {
        let paralysis = matches!(&effect.change,
            crate::spell::combat_batch::OwnerCombatChange::PlayerConditions { expected, next }
                if next.instances().iter().any(|condition|
                    condition.definition().condition_type()
                        == oteryn_gameplay_domain::domain::condition::ConditionType::Paralysis
                        && !expected.instances().contains(condition)));
        if runtime.contains_live_creature(effect.target)
            || (!paralysis
                && !matches!(
                    effect.change,
                    crate::spell::combat_batch::OwnerCombatChange::Damage { .. }
                ))
        {
            continue;
        }
        let facts = legal_player(
            tx,
            root,
            authority,
            runtime,
            states,
            room,
            objects,
            batch.caster,
            effect.target,
            modes,
        )
        .await?;
        let capture: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| SpellCastDisposition::Rejected)?;
        let expected = serde_json::json!([
            crate::spell::combat_execution::actor_atom(effect.target),
            facts.target_black
        ]);
        if !capture["pvp_targets"]
            .as_array()
            .is_some_and(|targets| targets.contains(&expected))
        {
            return Err(SpellCastDisposition::TargetIllegal);
        }
        // Condition-only harm still records aggression and combat locks through
        // the same fenced transaction; it has no health receipt or damage.
        let damage = if paralysis {
            0
        } else {
            let receipt = player
                .health_receipt(effect.target, effect.sub_ordinal)
                .ok_or(SpellCastDisposition::Rejected)?;
            u32::try_from(receipt.health_before - receipt.health_after)
                .map_err(|_| SpellCastDisposition::Rejected)?
        };
        let binding = Sha256::digest(format!("{batch:?}").as_bytes()).into();
        storage::record_live_pvp_harm_in_transaction(
            tx,
            authority,
            &facts,
            effect.sub_ordinal,
            binding,
            damage,
        )
        .await
        .map_err(|_| SpellCastDisposition::Rejected)?;
        let target_session = states
            .actors
            .iter()
            .find(|(a, _, _)| *a == effect.target)
            .ok_or(SpellCastDisposition::Rejected)?
            .1;
        pvp_locks.push((
            batch.caster,
            batch.command.game_session_id(),
            !facts.relation.target_aggressor_of_actor,
        ));
        pvp_locks.push((effect.target, target_session, false));
    }
    player.pvp_locks = pvp_locks;
    Ok(())
}

#[path = "pvp_live_locks.rs"]
mod locks;
pub(super) use locks::{PvpBlocker, lock_mut, logout_blocked, pz_blocked, tracked};

#[cfg(test)]
pub(super) mod faults {
    use std::cell::RefCell;
    use tokio::sync::oneshot;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Point {
        SwingHolderBusy,
        BeforeCommit,
        AfterCommit,
    }
    thread_local! {
        static ARMED: RefCell<Option<(Point, oneshot::Sender<()>)>> = const { RefCell::new(None) };
    }
    pub(in crate::gameplay_transport) fn arm(point: Point) -> oneshot::Receiver<()> {
        let (sender, receiver) = oneshot::channel();
        ARMED.with_borrow_mut(|armed| {
            assert!(armed.is_none(), "previous PvP fault was never consumed");
            *armed = Some((point, sender));
        });
        receiver
    }
    pub(super) fn take(point: Point) -> bool {
        ARMED.with_borrow_mut(|armed| {
            if let Some((_, sender)) = armed.take_if(|(pending, _)| *pending == point) {
                eprintln!("PVP_FAULT consumed={point:?}");
                let _ = sender.send(());
                true
            } else {
                false
            }
        })
    }

    #[test]
    fn pvp_live_fault_notification_requires_the_exact_point() {
        let mut consumed = arm(Point::BeforeCommit);
        assert_eq!(
            consumed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(!take(Point::AfterCommit));
        assert_eq!(
            consumed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        assert!(take(Point::BeforeCommit));
        assert_eq!(consumed.try_recv(), Ok(()));
        assert!(!take(Point::BeforeCommit));
    }
}

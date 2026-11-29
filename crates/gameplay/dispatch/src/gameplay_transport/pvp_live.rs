//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, StagedSpellBatch};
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
    legal_player_at(
        tx, root, authority, runtime, states, room, objects, actor, target, modes,
    )
    .await
}

type CombatTile<'a> = crate::durability::native_world_read::PreparedCombatTile<'a>;

#[derive(PartialEq, Eq)]
pub(super) struct PreparedPlayerFieldPvp<'a> {
    pvp: storage::PreparedLivePvpRead,
    source_position: crate::foundation::MovementPositionSnapshot,
    source_tile: CombatTile<'a>,
    target_tile: CombatTile<'a>,
    source_level: u32,
    target_level: u32,
}

impl<'a> PreparedPlayerFieldPvp<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn capture(
        authority: &item_tx::SpellItemAuthority,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &'a QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        target: ExactActorRef,
        destination: crate::foundation::MovementLocalPosition,
    ) -> Result<Self, SpellCastDisposition> {
        let reject = || SpellCastDisposition::TargetIllegal;
        if actor == target
            || states.is_dead(actor)
            || states.is_dead(target)
            || runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
            || runtime.actor_staff_visibility(target).is_ok_and(|f| f.0)
            || runtime.is_tibiadrome(actor)
            || runtime.is_tibiadrome(target)
        {
            return Err(reject());
        }
        let source = states
            .get(runtime, actor, authority.game_session_id())
            .ok_or_else(reject)?;
        let (_, session, victim) = states
            .actors
            .iter()
            .find(|(a, s, _)| *a == target && states.get(runtime, *a, *s).is_some())
            .ok_or_else(reject)?;
        if victim.vitals().health == 0 {
            return Err(reject());
        }
        let from = runtime.read_actor_position(actor).map_err(|_| reject())?;
        Ok(Self {
            pvp: storage::PreparedLivePvpRead::capture(runtime, authority, actor, target, *session)
                .map_err(|_| reject())?,
            source_position: from,
            source_tile: CombatTile::capture(room, runtime, objects, from.position())
                .map_err(|_| reject())?,
            target_tile: CombatTile::capture(room, runtime, objects, destination)
                .map_err(|_| reject())?,
            source_level: source.character_facts().level,
            target_level: victim.character_facts().level,
        })
    }

    pub(super) async fn read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &'a QualifiedNativeEntryRoom,
    ) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
        let reject = || SpellCastDisposition::TargetIllegal;
        let policy = crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
            tx,
            root,
            authority.runtime_scope(),
            authority.scope_generation(),
        )
        .await
        .map_err(|_| reject())?
        .ok_or_else(reject)?;
        let level = policy.bind(tx).protection_level();
        if self.source_level < level || self.target_level < level {
            return Err(reject());
        }
        let source_tile = self
            .source_tile
            .read(tx, authority, room)
            .await
            .map_err(|_| reject())?;
        let target_tile = self
            .target_tile
            .read(tx, authority, room)
            .await
            .map_err(|_| reject())?;
        let facts = storage::read_prepared_live_pvp_in_transaction(tx, root, authority, &self.pvp)
            .await
            .map_err(|_| reject())?;
        // Field contact bypasses secure mode and equipment admission.
        let source = PvpActor {
            level: self.source_level,
            in_protection_zone: source_tile.flags().protection_zone,
            on_no_pvp_tile: source_tile.no_pvp_zone(),
            post_login_immune: facts.post_login_immune,
            black_skull: facts.actor_black,
            secure_mode: false,
            expert_mode: oteryn_gameplay_combat_rules::pvp::ExpertMode::RedFist,
        };
        let target = PvpTarget {
            level: self.target_level,
            in_protection_zone: target_tile.flags().protection_zone,
            on_no_pvp_tile: target_tile.no_pvp_zone(),
            marked: facts.marked,
        };
        check_pvp_legality(facts.world, &source, &target, &facts.relation).map_err(|_| reject())?;
        Ok(facts)
    }
}

impl<'a> PreparedPlayerFieldPvp<'a> {
    #[allow(clippy::too_many_arguments)]
    fn capture_swing(
        authority: &item_tx::SpellItemAuthority,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &'a QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        target: ExactActorRef,
    ) -> Result<(Self, crate::foundation::MovementPositionSnapshot), DurabilityError> {
        let target_position = runtime
            .read_actor_position(target)
            .map_err(|_| DurabilityError::Unavailable)?;
        let read = Self::capture(
            authority,
            runtime,
            states,
            room,
            objects,
            actor,
            target,
            target_position.position(),
        )
        .map_err(|_| DurabilityError::Unavailable)?;
        if !super::attack::sees(read.source_position.position(), target_position.position()) {
            return Err(DurabilityError::Unavailable);
        }
        Ok((read, target_position))
    }

    async fn read_swing(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &'a QualifiedNativeEntryRoom,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, DurabilityError> {
        let unavailable = |_| DurabilityError::Unavailable;
        let source = self
            .source_tile
            .read(tx, authority, room)
            .await
            .map_err(unavailable)?;
        let victim = self
            .target_tile
            .read(tx, authority, room)
            .await
            .map_err(unavailable)?;
        let facts = storage::read_prepared_live_pvp_in_transaction(tx, root, authority, &self.pvp)
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
        let actor = PvpActor {
            level: self.source_level,
            in_protection_zone: source.flags().protection_zone,
            on_no_pvp_tile: source.no_pvp_zone(),
            post_login_immune: facts.post_login_immune,
            black_skull: facts.actor_black,
            secure_mode: modes.modes.secure,
            expert_mode: super::pvp_expert::effective_mode(modes.expert, facts.actor_black),
        };
        let target = PvpTarget {
            level: self.target_level,
            in_protection_zone: victim.flags().protection_zone,
            on_no_pvp_tile: victim.no_pvp_zone(),
            marked: facts.marked,
        };
        check_pvp_legality(facts.world, &actor, &target, &facts.relation)
            .map_err(|_| DurabilityError::Unavailable)?;
        if !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
            .await
            .map_err(|_| DurabilityError::Unavailable)?
        {
            return Err(DurabilityError::Unavailable);
        }
        Ok(facts)
    }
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
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    let reject = |_| SpellCastDisposition::TargetIllegal;
    let (prepared, _) = PreparedPlayerFieldPvp::capture_swing(
        authority, runtime, states, room, objects, actor, target,
    )
    .map_err(reject)?;
    prepared
        .read_swing(tx, root, authority, room, modes)
        .await
        .map_err(reject)
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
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
        room: Option<&QualifiedNativeEntryRoom>,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> bool {
        let Some(named) = target else { return true };
        let player = self
            .runtime
            .lock()
            .await
            .visible_entities()
            .players
            .iter()
            .find(|p| {
                p.actor.placement_identity() == named.identity && p.generation == named.generation
            })
            .map(|p| p.actor);
        let Some(player) = player else {
            return true;
        };
        if player == actor {
            return true;
        }
        let Some(room) = room else {
            return false;
        };
        let modes = self.states.attack.lock().await.expert_modes(actor, session);
        let Ok(id) = crate::foundation::CommandId::new(command_id) else {
            return false;
        };
        let legal = self
            .pvp_target_legal(
                permit,
                room,
                actor,
                player,
                CommandRef::new(session, id),
                modes,
            )
            .await
            .is_ok_and(|result| result.is_some());
        legal && self.states.attack.lock().await.expert_modes(actor, session) == modes
    }

    /// A source-fenced transaction is also used for target selection: no receipt or damage there.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_target_legal(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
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
        let digest = room.movement_cells().scope().generation_digest;
        let mut context = self;
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let owner = *ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence.item_fence(),
                    command,
                    digest,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let capture = || async {
                    let runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    let objects = owner.door.lock().await;
                    PreparedPlayerFieldPvp::capture_swing(
                        &authority, &runtime, &states, room, &objects, actor, target,
                    )
                };
                let Ok(prepared) = capture().await else {
                    tx.rollback().await?;
                    return Ok(None);
                };
                let result = prepared
                    .0
                    .read_swing(&mut tx, owner.root, &authority, room, modes)
                    .await
                    .ok()
                    .map(|f| f.target_black);
                tx.rollback().await?;
                let result = if capture().await.is_ok_and(|current| current == prepared) {
                    result
                } else {
                    None
                };
                Ok(result)
            })
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_swing(
        &self,
        permit: &mut SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        batch: OwnerCombatBatch,
        ordinal: u16,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        expected_black: bool,
        damage: crate::spell::cast::PreparedWheelAttackHit,
        condition: Option<(
            crate::foundation::ConditionDefinition,
            oteryn_simulation_determinism::DecisionOccurrenceId,
        )>,
    ) -> Result<bool, DurabilityError> {
        let Some(effect) = batch.effects.first() else {
            return Ok(false);
        };
        let target = effect.target;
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
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Some((_, target_session, _)) = states.actors.iter().find(|(a, _, _)| *a == target)
        else {
            return Ok(false);
        };
        let Ok(lease) = runtime.bound_attacker_lease(target, *target_session) else {
            return Ok(false);
        };
        let digest = runtime.content_pin().server_artifact_digest();
        let target_character = *lease.character_id().as_bytes();
        let effect_ordinal = effect.sub_ordinal;
        let Ok(mut physical) = runtime.stage_pvp_swing_batch(&batch, ordinal) else {
            return Ok(false);
        };
        if !physical.will_apply() {
            return Ok(false);
        }
        let Ok(mut player) =
            super::actor_spell::stage_player_batch_with_attack(&runtime, &states, &batch, &damage)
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
            ordinal,
            binding,
        };
        let mut window = permit.open_commit_window(hit, park);
        // Even cancellation before COMMIT retains enough state to prove rollback and release.
        window.mark_already_committed();
        drop((runtime, states));
        let mut context = (self, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, window) = ctx;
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
                        digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let prepared = {
                        let runtime = owner.runtime.lock().await;
                        let states = owner.states.spell_states.lock().await;
                        let objects = owner.door.lock().await;
                        PreparedPlayerFieldPvp::capture_swing(
                            &authority,
                            &runtime,
                            &states,
                            room,
                            &objects,
                            hit.batch.caster,
                            target,
                        )?
                    };
                    let facts = prepared
                        .0
                        .read_swing(&mut tx, owner.root, &authority, room, modes)
                        .await?;
                    if facts.target_black != expected_black {
                        return Err(DurabilityError::Unavailable);
                    }
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    {
                        let runtime = owner.runtime.lock().await;
                        let states = owner.states.spell_states.lock().await;
                        let objects = owner.door.lock().await;
                        if PreparedPlayerFieldPvp::capture_swing(
                            &authority, &runtime, &states, room, &objects, source, target,
                        )? != prepared
                        {
                            return Err(DurabilityError::Unavailable);
                        }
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
                        check_owner_batch(&runtime, &states, &hit.physical, Some(&hit.player))
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
                    let hit = window.attempt();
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
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Ok(checked) = check_owner_batch(
            &runtime,
            &states,
            &window.attempt().physical,
            Some(&window.attempt().player),
        ) else {
            return Ok(false);
        };
        let hit = window.install();
        Ok(install_owner_batch(
            &mut runtime,
            &mut states,
            hit.physical,
            Some(hit.player),
            checked,
        )
        .applied)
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
        let digest = self
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        let mut context = (self, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, window) = ctx;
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
                        digest,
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
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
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
                install_owner_batch(
                    &mut runtime,
                    &mut states,
                    hit.physical,
                    Some(hit.player),
                    checked,
                );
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

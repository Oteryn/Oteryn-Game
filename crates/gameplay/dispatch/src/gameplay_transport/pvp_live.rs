//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
    attack::{CombatPosition, combat_position},
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_gameplay_durability::durability::native_world_read::{self, PreparedCombatTileRead};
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
        tx, root, authority, runtime, states, room, objects, actor, target, modes, None,
    )
    .await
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
    let reject = || SpellCastDisposition::TargetIllegal;
    if runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
        || runtime.actor_staff_visibility(target).is_ok_and(|f| f.0)
    {
        return Err(reject());
    }
    if runtime.is_tibiadrome(actor) || runtime.is_tibiadrome(target) {
        return Err(reject());
    }
    let source = states
        .get(runtime, actor, authority.game_session_id())
        .ok_or_else(reject)?;
    let (_, session, state) = states
        .actors
        .iter()
        .find(|(a, s, _)| *a == target && states.get(runtime, *a, *s).is_some())
        .ok_or_else(reject)?;
    if actor == target
        || states.is_dead(actor)
        || states.is_dead(target)
        || state.vitals().health == 0
    {
        return Err(reject());
    }
    let from = runtime
        .read_actor_position(actor)
        .map_err(|_| reject())?
        .position();
    let to = field_destination.unwrap_or(
        runtime
            .read_actor_position(target)
            .map_err(|_| reject())?
            .position(),
    );
    if field_destination.is_none() && !super::attack::sees(from, to) {
        return Err(reject());
    }
    let source_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, from,
    )
    .await
    .map_err(|_| reject())?;
    let target_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, to,
    )
    .await
    .map_err(|_| reject())?;
    let facts = storage::read_live_pvp_in_transaction(
        tx, root, authority, runtime, actor, target, *session,
    )
    .await
    .map_err(|_| reject())?;
    check_player_legality(
        &facts,
        modes,
        (
            source.character_facts().level,
            source_tile.protection_zone(),
            source_tile.no_pvp_zone(),
        ),
        (
            state.character_facts().level,
            target_tile.protection_zone(),
            target_tile.no_pvp_zone(),
        ),
        field_destination.is_some(),
    )?;
    if field_destination.is_none()
        && !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
            .await
            .map_err(|_| reject())?
    {
        return Err(reject());
    }
    Ok(facts)
}

fn check_player_legality(
    facts: &storage::LivePvpFacts,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    source: (u32, bool, Option<bool>),
    target: (u32, bool, Option<bool>),
    field_contact: bool,
) -> Result<(), SpellCastDisposition> {
    let a = PvpActor {
        level: source.0,
        in_protection_zone: source.1,
        on_no_pvp_tile: source.2,
        post_login_immune: facts.post_login_immune,
        black_skull: facts.actor_black,
        secure_mode: modes.modes.secure,
        // Field contact is incidental damage, independent of the caster's fight modes.
        // The common legality check still enforces black-skull and relation rules.
        expert_mode: if field_contact {
            oteryn_gameplay_combat_rules::pvp::ExpertMode::RedFist
        } else {
            // A newly committed black skull removes Red Fist before its state refresh.
            super::pvp_expert::effective_mode(modes.expert, facts.actor_black)
        },
    };
    let t = PvpTarget {
        level: target.0,
        in_protection_zone: target.1,
        on_no_pvp_tile: target.2,
        marked: facts.marked,
    };
    check_pvp_legality(facts.world, &a, &t, &facts.relation)
        .map_err(|_| SpellCastDisposition::TargetIllegal)
}

pub(super) struct PreparedSwingTarget {
    actors: storage::PreparedPvpActors,
    source: (ExactActorRef, GameSessionId, u32, PreparedCombatTileRead),
    target: (ExactActorRef, GameSessionId, u32, PreparedCombatTileRead),
    positions: (CombatPosition, CombatPosition),
}

impl PreparedSwingTarget {
    pub(super) fn new(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        session: GameSessionId,
        target: ExactActorRef,
    ) -> Option<Self> {
        if actor == target
            || [actor, target].into_iter().any(|who| {
                states.is_dead(who)
                    || runtime.is_tibiadrome(who)
                    || runtime.actor_staff_visibility(who).is_ok_and(|f| f.0)
            })
        {
            return None;
        }
        let (_, target_session, target_state) = states
            .actors
            .iter()
            .find(|(a, s, _)| *a == target && states.get(runtime, *a, *s).is_some())?;
        if target_state.vitals().health == 0 {
            return None;
        }
        let from = runtime.read_actor_position(actor).ok()?;
        let to = runtime.read_actor_position(target).ok()?;
        if !super::attack::sees(from.position(), to.position()) {
            return None;
        }
        let source_level = states.get(runtime, actor, session)?.character_facts().level;
        let target_level = target_state.character_facts().level;
        let source_tile =
            native_world_read::prepare_combat_tile_read(room, runtime, objects, from.position())
                .ok()?;
        let target_tile =
            native_world_read::prepare_combat_tile_read(room, runtime, objects, to.position())
                .ok()?;
        Some(Self {
            actors: storage::PreparedPvpActors::new(
                runtime,
                actor,
                session,
                target,
                *target_session,
            )?,
            source: (actor, session, source_level, source_tile),
            target: (target, *target_session, target_level, target_tile),
            positions: (combat_position(from), combat_position(to)),
        })
    }

    pub(super) fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
    ) -> bool {
        Self::new(
            runtime,
            states,
            room,
            objects,
            self.source.0,
            self.source.1,
            self.target.0,
        )
        .is_some_and(|fresh| {
            fresh.actors.same_participants(&self.actors)
                && fresh.source == self.source
                && fresh.target == self.target
                && fresh.positions == self.positions
        })
    }

    pub(super) fn target(&self) -> ExactActorRef {
        self.target.0
    }

    async fn read_legality(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<Option<SwingPvpLegality>, DurabilityError> {
        use native_world_read::NativeWorldReadError;
        let read_tile = |result| match result {
            Ok(tile) => Ok(tile),
            Err(NativeWorldReadError::Items(error)) => Err(swing_read_error(error)),
            Err(_) => Ok(None),
        };
        let Some((source, _)) =
            read_tile(self.source.3.read_in_transaction(tx, authority, room).await)?
        else {
            return Ok(None);
        };
        let Some((target, _)) =
            read_tile(self.target.3.read_in_transaction(tx, authority, room).await)?
        else {
            return Ok(None);
        };
        let facts =
            match storage::read_prepared_live_pvp_in_transaction(tx, root, authority, &self.actors)
                .await
            {
                Ok(facts) => facts,
                Err(item_tx::SpellItemError::Rejected(_)) => return Ok(None),
                Err(error) => return Err(swing_read_error(error)),
            };
        if !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
            .await
            .map_err(swing_read_error)?
        {
            return Ok(None);
        }
        Ok(Some(SwingPvpLegality {
            facts,
            source: (
                self.source.2,
                source.flags().protection_zone,
                source.no_pvp_zone(),
            ),
            target: (
                self.target.2,
                target.flags().protection_zone,
                target.no_pvp_zone(),
            ),
        }))
    }
}

fn swing_read_error(error: item_tx::SpellItemError) -> DurabilityError {
    match error {
        item_tx::SpellItemError::Durability(error) => error,
        item_tx::SpellItemError::Database(error) => error.into(),
        _ => DurabilityError::Unavailable,
    }
}

pub(super) struct SwingPvpLegality {
    facts: storage::LivePvpFacts,
    source: (u32, bool, Option<bool>),
    target: (u32, bool, Option<bool>),
}

impl SwingPvpLegality {
    pub(super) fn black(
        &mut self,
        runtime: &ChannelRuntimeV1,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Option<bool> {
        self.facts.refresh_group_aggressor(runtime);
        self.qualified_black(modes)
    }

    pub(super) fn qualified_black(
        &self,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Option<bool> {
        check_player_legality(&self.facts, modes, self.source, self.target, false)
            .ok()
            .map(|()| self.facts.target_black)
    }
}

enum SwingWrite {
    Committed,
    Rejected,
    Retry,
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
    // A parked COMMIT keeps its authorization sealed until receipt reconciliation.
    _authorization: Option<std::sync::Arc<()>>,
}
fn check_pending_swing(
    hit: &mut PendingPvpHit,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
) -> Result<super::actor_spell::CheckedOwnerBatch, DurabilityError> {
    hit.player
        .reindex_pvp_swing(states)
        .map_err(|_| DurabilityError::Unavailable)?;
    check_owner_batch(runtime, states, &hit.physical, Some(&hit.player))
        .map_err(|_| DurabilityError::Unavailable)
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
                let result = legal_player(
                    &mut tx, owner.root, &authority, runtime, states, room, objects, actor, target,
                    modes,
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

    pub(super) async fn swing_pvp_legality(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        prepared: &PreparedSwingTarget,
    ) -> Result<Option<SwingPvpLegality>, DurabilityError> {
        #[cfg(test)]
        if super::attack::io_test::take(super::attack::io_test::Phase::SplashLegality) {
            return Err(DurabilityError::RootUnavailable);
        }
        let Some(fence) = self
            .current_quest_fence_durable(command.game_session_id())
            .await?
        else {
            return Ok(None);
        };
        let pass = self.root.try_issue_semantic_pass()?;
        let digest = room.compiled().server_digest();
        let mut context = (self, permit, room, prepared);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit, room, prepared) = ctx;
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
                let result = prepared
                    .read_legality(&mut tx, owner.root, &authority, room)
                    .await;
                tx.rollback().await?;
                result
            })
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_swing(
        &self,
        permit: &mut SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        prepared: PreparedSwingTarget,
        batch: OwnerCombatBatch,
        ordinal: u16,
        primary: ExactActorRef,
        expected_black: bool,
        damage: crate::spell::cast::PreparedWheelAttackHit,
        condition: Option<(
            crate::foundation::ConditionDefinition,
            oteryn_simulation_determinism::DecisionOccurrenceId,
        )>,
        leech: Option<&super::item_spell_augments::leech_projection::Target>,
    ) -> Result<bool, DurabilityError> {
        let Some(effect) = batch.effects.first() else {
            return Ok(false);
        };
        let target = effect.target;
        // A busy holder happens before there is a physical reservation or an unresolved write.
        // Leave the queued impact available to retry with its original ordinal.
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
        {
            let objects = self.door.lock().await;
            if !prepared.current_for(&runtime, &states, room, &objects) {
                return Ok(false);
            }
        }
        let Some((_, target_session, _)) = states.actors.iter().find(|(a, _, _)| *a == target)
        else {
            return Ok(false);
        };
        let Ok(lease) = runtime.bound_attacker_lease(target, *target_session) else {
            return Ok(false);
        };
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
        if let Some(leech) = leech
            && player
                .stage_pvp_swing_leech(&runtime, &physical, leech)
                .is_err()
        {
            return Ok(false);
        }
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
            _authorization: None,
        };
        let digest = runtime.content_pin().server_artifact_digest();
        drop(states);
        drop(runtime);
        let mut window = permit.open_commit_window(hit, park);
        // Even cancellation before COMMIT retains enough state to prove rollback and release.
        window.mark_already_committed();
        let mut context = (self, room, &prepared, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, room, prepared, window) = ctx;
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
                    #[cfg(test)]
                    super::attack::io_test::pause(super::attack::io_test::Phase::Pvp).await;
                    let Some(mut legality) = prepared
                        .read_legality(&mut tx, owner.root, &authority, room)
                        .await?
                    else {
                        tx.rollback().await?;
                        return Ok(SwingWrite::Rejected);
                    };
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    let target_session = prepared.target.1;
                    window.attempt_mut().player.pvp_locks = vec![
                        (
                            source,
                            source_session,
                            !legality.facts.relation.target_aggressor_of_actor,
                        ),
                        (target, target_session, false),
                    ];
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
                        &legality.facts,
                        ordinal,
                        hit.binding,
                        damage,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    #[cfg(test)]
                    super::attack::io_test::pause(super::attack::io_test::Phase::PvpFinal).await;
                    // Never wait on a Channel lock with a SQL transaction open.
                    let mut validate = || {
                        let runtime = owner.runtime.try_lock().map_err(|_| {
                            #[cfg(test)]
                            super::attack::io_test::signal(
                                super::attack::io_test::Phase::PvpContended,
                            );
                            DurabilityError::RootUnavailable
                        })?;
                        let states = owner
                            .states
                            .spell_states
                            .try_lock()
                            .map_err(|_| DurabilityError::RootUnavailable)?;
                        let objects = owner
                            .door
                            .try_lock()
                            .map_err(|_| DurabilityError::RootUnavailable)?;
                        let mut attack = owner
                            .states
                            .attack
                            .try_lock()
                            .map_err(|_| DurabilityError::RootUnavailable)?;
                        if !prepared.current_for(&runtime, &states, room, &objects)
                            || !attack.holds_swing(
                                source,
                                source_session,
                                primary,
                                window.attempt().batch.command,
                            )
                            || legality.black(&runtime, attack.expert_modes(source, source_session))
                                != Some(expected_black)
                        {
                            return Ok(false);
                        }
                        let hit = window.attempt_mut();
                        check_pending_swing(hit, &runtime, &states)?;
                        hit.player.seal_pvp_swing_environment();
                        // Keep the authorization invariant through COMMIT without holding the Channel.
                        hit._authorization = Some(attack.seal_pvp_commit(source, source_session));
                        Ok(true)
                    };
                    match validate() {
                        Ok(true) => {}
                        Ok(false) => {
                            tx.rollback().await?;
                            return Ok(SwingWrite::Rejected);
                        }
                        Err(DurabilityError::RootUnavailable) => {
                            tx.rollback().await?;
                            return Ok(SwingWrite::Retry);
                        }
                        Err(error) => return Err(error),
                    };
                    #[cfg(test)]
                    if faults::take(faults::Point::BeforeCommit) {
                        return Err(DurabilityError::Unavailable);
                    }
                    storage::commit_live_pvp_transaction(tx, deadline, window).await?;
                    Ok(SwingWrite::Committed)
                })
            })
            .await;
        match result {
            Ok(SwingWrite::Committed) => {}
            Ok(outcome @ (SwingWrite::Rejected | SwingWrite::Retry)) => {
                if self
                    .runtime
                    .lock()
                    .await
                    .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                    .is_ok()
                {
                    window.release();
                }
                return if matches!(outcome, SwingWrite::Retry) {
                    Err(DurabilityError::RootUnavailable)
                } else {
                    Ok(false)
                };
            }
            Err(DurabilityError::RootUnavailable) => {
                // The holder refused before COMMIT, but reconcile the parked reservation
                // before a queued retry can claim it again.
                return Err(DurabilityError::RootUnavailable);
            }
            Err(_) => return Ok(false),
        }
        #[cfg(test)]
        if faults::take(faults::Point::AfterCommit) {
            return Ok(false);
        }
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Ok(checked) = check_pending_swing(window.attempt_mut(), &runtime, &states) else {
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
                let Ok(checked) = check_pending_swing(window.attempt_mut(), &runtime, &states)
                else {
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

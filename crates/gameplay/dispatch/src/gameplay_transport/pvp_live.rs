//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::native_world_read::PreparedProjectileMap;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, StagedSpellBatch};
use crate::foundation::{GameSessionId, MovementLocalPosition};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::pvp_expert::ExpertFightModes;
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
    PvpLegality::new(
        runtime,
        states,
        room,
        objects,
        actor,
        authority.game_session_id(),
        target,
        field_destination,
    )
    .ok_or(SpellCastDisposition::TargetIllegal)?
    .read(tx, root, authority, room, modes)
    .await
}

#[derive(PartialEq, Eq)]
struct PvpParticipants {
    actor: ExactActorRef,
    target: ExactActorRef,
    source_session: GameSessionId,
    target_session: GameSessionId,
    from: MovementLocalPosition,
    to: MovementLocalPosition,
    source_level: u32,
    target_level: u32,
}

impl PvpParticipants {
    fn read(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        source_session: GameSessionId,
        target: ExactActorRef,
        field_destination: Option<MovementLocalPosition>,
    ) -> Option<Self> {
        if runtime.actor_staff_visibility(actor).is_ok_and(|f| f.0)
            || runtime.actor_staff_visibility(target).is_ok_and(|f| f.0)
        {
            return None;
        }
        if runtime.is_tibiadrome(actor) || runtime.is_tibiadrome(target) {
            return None;
        }
        let source = states.get(runtime, actor, source_session)?;
        let (_, session, state) = states
            .actors
            .iter()
            .find(|(a, s, _)| *a == target && states.get(runtime, *a, *s).is_some())?;
        if actor == target
            || states.is_dead(actor)
            || states.is_dead(target)
            || state.vitals().health == 0
        {
            return None;
        }
        let from = runtime.read_actor_position(actor).ok()?.position();
        let to = field_destination.unwrap_or(runtime.read_actor_position(target).ok()?.position());
        if field_destination.is_none() && !super::attack::sees(from, to) {
            return None;
        }
        Some(Self {
            actor,
            target,
            source_session,
            target_session: *session,
            from,
            to,
            source_level: source.character_facts().level,
            target_level: state.character_facts().level,
        })
    }
}

pub(super) struct PvpLegality {
    participants: PvpParticipants,
    map: PreparedProjectileMap,
    identities: storage::LivePvpRead,
    field_destination: Option<MovementLocalPosition>,
}

impl PvpLegality {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        source_session: GameSessionId,
        target: ExactActorRef,
        field_destination: Option<MovementLocalPosition>,
    ) -> Option<Self> {
        let participants = PvpParticipants::read(
            runtime,
            states,
            actor,
            source_session,
            target,
            field_destination,
        )?;
        let identities = storage::LivePvpRead::new(
            runtime,
            actor,
            source_session,
            target,
            participants.target_session,
        )?;
        Some(Self {
            participants,
            map: PreparedProjectileMap::new(room, runtime, objects).ok()?,
            identities,
            field_destination,
        })
    }

    pub(super) fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
    ) -> bool {
        let p = &self.participants;
        self.map.current_for(room, runtime, objects)
            && self.identities.current_for(runtime)
            && PvpParticipants::read(
                runtime,
                states,
                p.actor,
                p.source_session,
                p.target,
                self.field_destination,
            )
            .as_ref()
                == Some(p)
    }

    async fn read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        modes: ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
        let reject = || SpellCastDisposition::TargetIllegal;
        let p = &self.participants;
        let source_tile = self
            .map
            .read_combat_tile(tx, authority, room, p.from)
            .await
            .map_err(|_| reject())?;
        let target_tile = self
            .map
            .read_combat_tile(tx, authority, room, p.to)
            .await
            .map_err(|_| reject())?;
        let facts = storage::read_live_pvp_in_transaction(tx, root, authority, &self.identities)
            .await
            .map_err(|_| reject())?;
        let a = PvpActor {
            level: p.source_level,
            in_protection_zone: source_tile.flags().protection_zone,
            on_no_pvp_tile: source_tile.no_pvp_zone(),
            post_login_immune: facts.post_login_immune,
            black_skull: facts.actor_black,
            secure_mode: modes.modes.secure,
            // Field contact is incidental damage, independent of the caster's fight modes.
            // The common legality check still enforces black-skull and relation rules.
            expert_mode: if self.field_destination.is_some() {
                oteryn_gameplay_combat_rules::pvp::ExpertMode::RedFist
            } else {
                // A newly committed black skull removes Red Fist before its state refresh.
                super::pvp_expert::effective_mode(modes.expert, facts.actor_black)
            },
        };
        let t = PvpTarget {
            level: p.target_level,
            in_protection_zone: target_tile.flags().protection_zone,
            on_no_pvp_tile: target_tile.no_pvp_zone(),
            marked: facts.marked,
        };
        check_pvp_legality(facts.world, &a, &t, &facts.relation).map_err(|_| reject())?;
        if self.field_destination.is_none()
            && !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
                .await
                .map_err(|_| reject())?
        {
            return Err(reject());
        }
        Ok(facts)
    }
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
        let Some(read) = PvpLegality::new(
            runtime,
            states,
            room,
            objects,
            actor,
            command.game_session_id(),
            target,
            None,
        ) else {
            return Ok(None);
        };
        self.read_pvp_target_legal(permit, room, &read, command, modes)
            .await
    }

    pub(super) async fn read_pvp_target_legal(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        read: &PvpLegality,
        command: CommandRef,
        modes: ExpertFightModes,
    ) -> Result<Option<bool>, DurabilityError> {
        let Some(fence) = self
            .current_quest_fence_durable(command.game_session_id())
            .await?
        else {
            return Ok(None);
        };
        let pass = self.root.try_issue_semantic_pass()?;
        let mut context = (self, read);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, read) = ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence.item_fence(),
                    command,
                    room.movement_cells().scope().generation_digest,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let result = read
                    .read(&mut tx, owner.root, &authority, room, modes)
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
        mut runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        mut states: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        room: &QualifiedNativeEntryRoom,
        objects: tokio::sync::MutexGuard<'_, LocalObjectRuntime>,
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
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
        let pass = self.root.try_issue_semantic_pass()?;
        let Some(legality) = PvpLegality::new(
            &runtime,
            &states,
            room,
            &objects,
            batch.caster,
            batch.command.game_session_id(),
            target,
            None,
        ) else {
            return Ok(false);
        };
        let target_session = *target_session;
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
        let source = batch.caster;
        let source_session = batch.command.game_session_id();
        player.pvp_locks = vec![
            (source, source_session, false),
            (target, target_session, false),
        ];
        if states.deaths.try_reserve(batch.effects.len()).is_err()
            || states.pvp_locks.try_reserve(2).is_err()
            || runtime.reserve_spell_batch(&mut physical).is_err()
        {
            return Ok(false);
        }
        // Validate under the same guards that reserved both actor slots. The
        // reservation protects this preflight across the detached SQL writer.
        if check_owner_batch(&runtime, &states, &physical, Some(&player)).is_err() {
            let _ = runtime.release_definitely_uncommitted_spell_batch(&physical);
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
        drop(objects);
        drop(states);
        drop(runtime);
        let mut context = (self, &legality, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, legality, window) = ctx;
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
                    let facts = legality
                        .read(&mut tx, owner.root, &authority, room, modes)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if facts.target_black != expected_black {
                        return Err(DurabilityError::Unavailable);
                    }
                    if let Some((_, _, starts_pz_lock)) =
                        window.attempt_mut().player.pvp_locks.first_mut()
                    {
                        *starts_pz_lock = !facts.relation.target_aggressor_of_actor;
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
                    #[cfg(test)]
                    super::attack::sql_observation_test::check(
                        owner,
                        super::attack::sql_observation_test::CombatSql::PvpCommit,
                    )
                    .await;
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
        let (mut runtime, mut states, _, _) = self.lock_attack_owners().await;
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
        let (mut runtime, mut states, _, _) = self.lock_attack_owners().await;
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

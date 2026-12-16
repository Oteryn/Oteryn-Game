//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
    attack::HitModifiers,
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment::{self, EquipmentAuthority, EquipmentSnapshot};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::GameSessionId;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, MovementLocalPosition, StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, WorldPvpType, check_pvp_legality};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;

/// Crystal's spell wrapper permits a black-skull caster's aggressive spell
/// only when it has positive range and the caster already holds an attack target.
pub(super) async fn skull_allows_spell(
    tx: &mut Transaction<'_, Postgres>,
    authority: &item_tx::SpellItemAuthority,
    spell: &crate::spell::SpellDefinition,
    has_attacked_creature: bool,
) -> bool {
    !spell.aggressive
        || (spell.range_tiles.is_some_and(|range| range > 0) && has_attacked_creature)
        || matches!(
            storage::read_current_black_skull_in_transaction(tx, authority).await,
            Ok(false)
        )
}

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
    .map_err(|_| SpellCastDisposition::TargetIllegal)
}

#[derive(Debug)]
enum PvpRefusal {
    Illegal,
    Unavailable(DurabilityError),
}

impl From<item_tx::SpellItemError> for PvpRefusal {
    fn from(error: item_tx::SpellItemError) -> Self {
        match error {
            item_tx::SpellItemError::Durability(error) => Self::Unavailable(error),
            item_tx::SpellItemError::Database(error) => Self::Unavailable(error.into()),
            _ => Self::Illegal,
        }
    }
}

impl From<character_equipment::EquipmentError> for PvpRefusal {
    fn from(error: character_equipment::EquipmentError) -> Self {
        match error {
            character_equipment::EquipmentError::Durability(error) => Self::Unavailable(error),
            character_equipment::EquipmentError::Database(error) => Self::Unavailable(error.into()),
            character_equipment::EquipmentError::Rejected(_) => Self::Illegal,
        }
    }
}

pub(super) fn retryable_pvp(error: &DurabilityError) -> bool {
    matches!(
        error,
        DurabilityError::RootNotReady
            | DurabilityError::HolderBusy(_)
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)
    )
}

fn pvp_tile_refusal(error: crate::spell::world_execution::WorldRelocationError) -> PvpRefusal {
    match error {
        crate::spell::world_execution::WorldRelocationError::Items(error) => error.into(),
        _ => PvpRefusal::Illegal,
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
) -> Result<storage::LivePvpFacts, PvpRefusal> {
    let reject = || PvpRefusal::Illegal;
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
    let to = runtime
        .read_actor_position(target)
        .map_err(|_| reject())?
        .position();
    if !super::attack::sees(from, to) {
        return Err(reject());
    }
    let source_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, from,
    )
    .await
    .map_err(pvp_tile_refusal)?;
    let target_tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx, authority, room, runtime, objects, to,
    )
    .await
    .map_err(pvp_tile_refusal)?;
    let facts = storage::read_live_pvp_in_transaction(
        tx, root, authority, runtime, actor, target, *session,
    )
    .await?;
    let a = PvpActor {
        level: source.character_facts().level,
        in_protection_zone: source_tile.protection_zone(),
        on_no_pvp_tile: source_tile.no_pvp_zone(),
        post_login_immune: facts.post_login_immune,
        black_skull: facts.actor_black,
        secure_mode: modes.modes.secure,
        // A newly committed black skull removes Red Fist before its state refresh.
        expert_mode: super::pvp_expert::effective_mode(modes.expert, facts.actor_black),
    };
    let t = PvpTarget {
        level: state.character_facts().level,
        in_protection_zone: target_tile.protection_zone(),
        on_no_pvp_tile: target_tile.no_pvp_zone(),
        marked: facts.marked,
    };
    check_pvp_legality(facts.world, &a, &t, &facts.relation).map_err(|_| reject())?;
    Ok(facts)
}

pub(super) struct StagedPvpEquipment {
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    equipment: EquipmentSnapshot,
    charges: Option<CombatCharges>,
}

impl StagedPvpEquipment {
    async fn check(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        runtime: &ChannelRuntimeV1,
        facts: &storage::LivePvpFacts,
        target: ExactActorRef,
    ) -> Result<(), DurabilityError> {
        let binding = runtime.binding();
        if self.actor != target
            || self.fence.runtime_scope != binding.runtime_scope()
            || self.fence.scope_ownership_generation != binding.scope_generation()
            || self.equipment.content_digest != runtime.content_pin().server_artifact_digest()
            || !facts.matches_equipment_fence(&self.fence)
            || !runtime
                .bound_attacker_lease(target, self.fence.game_session_id)
                .is_ok_and(|lease| {
                    lease.generation() == self.fence.character_lease_generation
                        && lease.character_id().as_bytes() == self.fence.character_id.as_bytes()
                })
        {
            return Err(DurabilityError::RootNotReady);
        }
        character_equipment::check_combat_equipment_revisions(tx, &self.equipment).await
    }
}

pub(super) struct PvpSwingTarget<'a> {
    pub(super) black: bool,
    equipment: &'a StagedPvpEquipment,
}

impl PvpSwingTarget<'_> {
    pub(super) fn charges(&self) -> Option<&CombatCharges> {
        self.equipment.charges.as_ref()
    }
}

pub(super) struct PvpSwingProtection<'a> {
    pub(super) leech: Option<&'a crate::spell::delayed_execution::SpellLeechTarget>,
    pub(super) target: PvpSwingTarget<'a>,
    pub(super) spends: BTreeSet<[u8; 16]>,
    pub(super) block: Option<super::attack::PvpBlock>,
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
    expired_equipment_of: Option<GameSessionId>,
    modifiers: HitModifiers,
    impact_position: Option<MovementLocalPosition>,
    block: Option<super::attack::PvpBlock>,
    ordinal: u16,
    binding: [u8; 32],
}
fn park(hit: PendingPvpHit) -> Box<dyn std::any::Any + Send> {
    Box::new(super::actor_spell::native_combat_cast::UnresolvedSpellCommit::Pvp(Box::new(hit)))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn check_pvp_selection(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
        equipment: Result<Option<StagedPvpEquipment>, DurabilityError>,
    ) -> Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
        use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
        let Some(named) = target else { return Ok(()) };
        let visible = runtime.visible_entities();
        let Some(player) = visible.players.iter().find(|p| {
            p.actor.placement_identity() == named.identity && p.generation == named.generation
        }) else {
            return Ok(());
        };
        if player.actor == actor {
            return Ok(());
        }
        let refusal = |error: DurabilityError| {
            if retryable_pvp(&error) {
                RefusalDetail::Busy
            } else {
                super::pvp_expert::root_refusal(&error)
            }
        };
        let equipment = equipment.map_err(refusal)?;
        let modes = self.states.attack.lock().await.expert_modes(actor, session);
        let id = crate::foundation::CommandId::new(command_id)
            .map_err(|_| RefusalDetail::InvalidRequest)?;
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
            equipment.as_ref(),
            #[cfg(test)]
            faults::EquipmentCheckpoint::Selection,
        )
        .await
        .map_err(refusal)?
        .map(|_| ())
        .ok_or(RefusalDetail::TargetNotAllowed)
    }

    /// A source-fenced transaction is also used for target selection: no receipt or damage there.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_target_legal<'a>(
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
        equipment: Option<&'a StagedPvpEquipment>,
        #[cfg(test)] checkpoint: faults::EquipmentCheckpoint,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        #[cfg(test)]
        if checkpoint != faults::EquipmentCheckpoint::Selection {
            faults::equipment_read(checkpoint).await;
        }
        if states.player_hidden_from(runtime, actor, target, self.owner_now()) {
            return Ok(None);
        }
        let Some(fence) = self
            .root
            .with_periodic_lock_budget(self.current_quest_fence_durable(command.game_session_id()))
            .await
            .inspect_err(|error| {
                if let Some(busy) = super::checkout_outcome(error) {
                    super::flag_busy(busy);
                }
            })?
        else {
            return Ok(None);
        };
        #[cfg(test)]
        if faults::take(faults::Point::ImpactHolderBusy) {
            return Err(DurabilityError::RootNotReady);
        }
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let mut context = (self, permit, runtime, states, room, objects, equipment);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit, runtime, states, room, objects, equipment) = ctx;
                let mut tx = owner
                    .root
                    .with_periodic_lock_budget(item_tx::begin_spell_owner_transaction(
                        holder, deadline,
                    ))
                    .await?;
                let result = async {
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
                    .await?;
                    // Tile reads also join game_item_instances. Acquire both
                    // relation locks without waiting before issuing those reads.
                    character_equipment::lock_combat_equipment_tables(&mut tx)
                        .await
                        .map_err(PvpRefusal::Unavailable)?;
                    let staged =
                        equipment.ok_or(PvpRefusal::Unavailable(DurabilityError::RootNotReady))?;
                    storage::lock_swing_guilds(
                        &mut tx,
                        authority.character_id_bytes(),
                        *staged.fence.character_id.as_bytes(),
                    )
                    .await
                    .map_err(PvpRefusal::Unavailable)?;
                    let facts = legal_player_at(
                        &mut tx, owner.root, &authority, runtime, states, room, objects, actor,
                        target, modes,
                    )
                    .await?;
                    let equipment = staged;
                    equipment
                        .check(&mut tx, runtime, &facts, target)
                        .await
                        .map_err(PvpRefusal::Unavailable)?;
                    if !equipment.equipment.items.is_empty() && equipment.charges.is_none() {
                        return Err(PvpRefusal::Illegal);
                    }
                    Ok(PvpSwingTarget {
                        black: facts.target_black,
                        equipment,
                    })
                }
                .await;
                tx.rollback().await?;
                match result {
                    Ok(target) => Ok(Some(target)),
                    Err(PvpRefusal::Illegal) => Ok(None),
                    Err(PvpRefusal::Unavailable(error)) => Err(error),
                }
            })
        })
        .await
    }

    async fn read_charge_protection(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: GameSessionId,
        digest: [u8; 32],
    ) -> Result<(EquipmentAuthority, EquipmentSnapshot, CombatCharges), PvpRefusal> {
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_in_transaction(tx, session)
                .await
                .map_err(PvpRefusal::Unavailable)?;
        let fence = super::item_fence_of(current).ok_or(PvpRefusal::Illegal)?;
        let (authority, equipment) = character_equipment::read_combat_equipment_in_transaction(
            tx,
            self.root,
            self.character,
            self.holder,
            &fence,
            digest,
        )
        .await?;
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(PvpRefusal::Illegal)?;
        let charges = CombatCharges::qualify(&equipment, native).ok_or(PvpRefusal::Illegal)?;
        Ok((authority, equipment, charges))
    }

    /// Resolve the current target under the runtime lock, then read its worn rows
    /// with neither the Channel nor the physical lane held.
    pub(super) async fn stage_pvp_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: [u8; 32],
    ) -> Result<Option<StagedPvpEquipment>, DurabilityError> {
        let read = self
            .root
            .observe_movement_equipment(self.character, self.holder, session, digest)
            .await;
        let read = match read.map_err(PvpRefusal::from) {
            Ok(read) => read,
            Err(PvpRefusal::Illegal) => return Ok(None),
            Err(PvpRefusal::Unavailable(error)) => return Err(error),
        };
        let charges = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| CombatCharges::qualify(read.equipment(), native));
        Ok(Some(StagedPvpEquipment {
            actor,
            fence: *read.fence(),
            equipment: read.equipment().clone(),
            charges,
        }))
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
        protection: PvpSwingProtection<'_>,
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
        #[cfg(test)]
        faults::equipment_read(faults::EquipmentCheckpoint::Commit).await;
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
            return Err(DurabilityError::RootNotReady);
        }
        let Some(fence) = self
            .root
            .with_periodic_lock_budget(
                self.current_quest_fence_durable(batch.command.game_session_id()),
            )
            .await?
        else {
            return Ok(false);
        };
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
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
        if let Some(leech) = protection.leech
            && player
                .stage_pvp_swing_leech(runtime, &physical, leech)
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
        for item in &protection.spends {
            binding.update(item);
        }
        if let Some((definition, occurrence)) = condition {
            binding.update(format!("{definition:?}{occurrence:?}").as_bytes());
        }
        let binding = binding.finalize().into();
        let hit = PendingPvpHit {
            batch,
            physical,
            player,
            target_character,
            expired_equipment_of: None,
            modifiers,
            impact_position: runtime
                .read_actor_position(target)
                .ok()
                .map(|at| at.position()),
            block: protection.block,
            ordinal,
            binding,
        };
        let mut window = permit.open_commit_window(hit, park);
        // Dropping the window on cancellation retains the exact physical reservation.
        let mut context = (
            self,
            &mut *runtime,
            &mut *states,
            objects,
            &mut window,
            protection,
        );
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, runtime, states, objects, window, protection) = ctx;
                    let mut tx = owner
                        .root
                        .with_periodic_lock_budget(item_tx::begin_field_owner_transaction(
                            holder, deadline,
                        ))
                        .await?;
                    let hit = window.attempt();
                    let authority = match item_tx::assert_spell_item_authority_in_transaction(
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
                    .map_err(PvpRefusal::from)
                    {
                        Ok(authority) => authority,
                        Err(PvpRefusal::Illegal) => return Ok(false),
                        Err(PvpRefusal::Unavailable(error)) => return Err(error),
                    };
                    storage::lock_swing_guilds(
                        &mut tx,
                        authority.character_id_bytes(),
                        target_character,
                    )
                    .await?;
                    let facts = match legal_player_at(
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
                    )
                    .await
                    {
                        Ok(facts) => facts,
                        Err(PvpRefusal::Illegal) => return Ok(false),
                        Err(PvpRefusal::Unavailable(error)) => return Err(error),
                    };
                    if facts.target_black != protection.target.black {
                        return Err(DurabilityError::RootNotReady);
                    }
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    let target_session = states
                        .actors
                        .iter()
                        .find(|(a, _, _)| *a == target)
                        .ok_or(DurabilityError::Unavailable)?
                        .1;
                    if !owner
                        .states
                        .player_trades
                        .allows_combat_write(source_session, [])
                        || !owner
                            .states
                            .player_trades
                            .allows_combat_write(target_session, protection.spends.iter().copied())
                    {
                        return Ok(false);
                    }
                    let equipment = protection.target.equipment;
                    let digest = runtime.content_pin().server_artifact_digest();
                    let equipment_authority = if protection.spends.is_empty() {
                        None
                    } else {
                        Some(
                            character_equipment::assert_combat_equipment_authority(
                                &mut tx,
                                owner.root,
                                owner.character,
                                owner.holder,
                                &equipment.fence,
                                digest,
                            )
                            .await
                            .map_err(
                                |error| match PvpRefusal::from(error) {
                                    PvpRefusal::Unavailable(error) => error,
                                    PvpRefusal::Illegal => DurabilityError::RootNotReady,
                                },
                            )?,
                        )
                    };
                    equipment.check(&mut tx, runtime, &facts, target).await?;
                    if let Some(equipment_authority) = equipment_authority {
                        let charges = equipment
                            .charges
                            .as_ref()
                            .ok_or(DurabilityError::RootNotReady)?;
                        let expired = charges
                            .spend(
                                &mut tx,
                                &equipment_authority,
                                (hit.batch.command, ordinal, hit.binding),
                                digest,
                                &protection.spends,
                            )
                            .await?;
                        if expired {
                            window.attempt_mut().expired_equipment_of = Some(target_session);
                        }
                    }
                    window.attempt_mut().player.pvp_locks =
                        harm_locks(&facts, (source, source_session), (target, target_session))
                            .into();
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
                    if let Err(refusal) = storage::record_live_pvp_harm_in_transaction(
                        &mut tx,
                        &authority,
                        &facts,
                        ordinal,
                        hit.binding,
                        damage,
                    )
                    .await
                    .map_err(PvpRefusal::from)
                    {
                        // A definite refusal rolls back the hit and lets the queue drop it.
                        return match refusal {
                            PvpRefusal::Illegal => Ok(false),
                            PvpRefusal::Unavailable(error) => Err(error),
                        };
                    }
                    #[cfg(test)]
                    if faults::take(faults::Point::BeforeCommit) {
                        return Err(DurabilityError::Unavailable);
                    }
                    let hit = window.attempt();
                    check_owner_batch(runtime, states, &hit.physical, Some(&hit.player))
                        .map_err(|_| DurabilityError::Unavailable)?;
                    storage::commit_live_pvp_transaction(tx.into_inner(), deadline, window).await?;
                    Ok(true)
                })
            })
            .await;
        if !matches!(result, Ok(true)) {
            if (!window.commit_called()
                || matches!(
                    result,
                    Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout)
                ))
                && runtime
                    .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                    .is_ok()
            {
                window.release();
                return result;
            }
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        #[cfg(test)]
        if faults::take(faults::Point::AfterCommit) {
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        let Ok(checked) = check_owner_batch(
            runtime,
            states,
            &window.attempt().physical,
            Some(&window.attempt().player),
        ) else {
            return Err(DurabilityError::CommitOutcomeUnknown);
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
        #[cfg(test)]
        faults::take(faults::Point::RecoveryRuntimeWait);
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Some(pass) = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                None
            }
        }) else {
            return;
        };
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
        let mut attack = self.states.attack.lock().await;
        let hit = window.attempt();
        let Some(effect) = hit.batch.effects.first() else {
            return;
        };
        let crate::spell::combat_batch::OwnerCombatChange::Damage { magnitude, .. } =
            &effect.change
        else {
            return;
        };
        let block = hit.block;
        let (target, ordinal, magnitude) = (effect.target, hit.ordinal, *magnitude);
        match result {
            Ok(true) => {
                let Ok(checked) =
                    check_owner_batch(&runtime, &states, &hit.physical, Some(&hit.player))
                else {
                    return;
                };
                let hit = window.install();
                if self.install_pvp_hit(&mut runtime, &mut states, hit, checked) {
                    attack.reconcile_pvp_impact(command, ordinal, target, Some((magnitude, block)));
                    states.owner_wake.notify_one();
                }
            }
            Ok(false) => {
                if runtime
                    .release_definitely_uncommitted_spell_batch(&hit.physical)
                    .is_ok()
                {
                    window.release();
                    attack.reconcile_pvp_impact(command, ordinal, target, None);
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
        if applied && let Some(session) = hit.expired_equipment_of {
            self.states.tutorial_sessions.inventory_changed(session);
        }
        applied
    }
}

/// For a legal hit, both actors receive logout locks. A war also PZ-locks
/// both actors, including when the caster is retaliating.
pub(super) fn harm_locks(
    facts: &storage::LivePvpFacts,
    (source, source_session): (ExactActorRef, GameSessionId),
    (target, target_session): (ExactActorRef, GameSessionId),
) -> [(ExactActorRef, GameSessionId, bool); 2] {
    // legal_player_at refuses same-party harm before any of these writers.
    // Guild war and Retro Open harm both lock both sides.
    let both = facts.relation.war_between || facts.world == WorldPvpType::RetroOpen;
    [
        (
            source,
            source_session,
            both || !facts.relation.target_aggressor_of_actor,
        ),
        (target, target_session, both),
    ]
}

#[derive(Debug)]
pub(super) struct SpellTargetEquipment {
    pub(super) actor: ExactActorRef,
    pub(super) snapshot: EquipmentSnapshot,
    pub(super) charges: CombatCharges,
}

#[derive(Debug, Default)]
pub(super) struct SpellProtection {
    pub(super) equipment: Vec<SpellTargetEquipment>,
    pub(super) spends: Vec<(u16, BTreeSet<[u8; 16]>)>,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn capture_spell_equipment(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        facts: &storage::LivePvpFacts,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: [u8; 32],
    ) -> Result<Option<SpellTargetEquipment>, SpellCastDisposition> {
        if storage::unarmoured_pvp_target_in_transaction(tx, facts)
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?
        {
            return Ok(None);
        }
        let (_, snapshot, charges) = self
            .read_charge_protection(tx, session, digest)
            .await
            .map_err(|_| SpellCastDisposition::Rejected)?;
        Ok(Some(SpellTargetEquipment {
            actor,
            snapshot,
            charges,
        }))
    }
}

/// A spend is sealed to the defender's equipment owner in this physical
/// transaction. The native writer uses it only after admitting a new cast.
pub(super) struct SpellChargeWrite {
    authority: EquipmentAuthority,
    charges: CombatCharges,
    items: BTreeSet<[u8; 16]>,
    hit: (CommandRef, u16, [u8; 32]),
    session: GameSessionId,
}

impl SpellChargeWrite {
    pub(super) async fn apply(
        self,
        tx: &mut crate::durability::item_mint_audit::Type2Transaction<'_>,
        digest: [u8; 32],
    ) -> Result<Option<GameSessionId>, DurabilityError> {
        let retired = self
            .charges
            .spend(tx, &self.authority, self.hit, digest, &self.items)
            .await?;
        Ok(retired.then_some(self.session))
    }
}

/// Native spells write harm in their existing cost/training SQL transaction.
#[allow(clippy::too_many_arguments)]
pub(super) async fn record_spell_harm(
    tx: &mut Transaction<'_, Postgres>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    batch: &OwnerCombatBatch,
    player: &mut PlayerBatchPreflight,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    field_cast: bool,
    protection: &SpellProtection,
) -> Result<Vec<SpellChargeWrite>, SpellCastDisposition> {
    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
    let mut pvp_locks = Vec::new();
    let mut charge_writes: Vec<SpellChargeWrite> = Vec::new();
    let digest = runtime.content_pin().server_artifact_digest();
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
            owner.root,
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
        let (_, target_session, target_state) = states
            .actors
            .iter()
            .find(|(a, _, _)| *a == effect.target)
            .ok_or(SpellCastDisposition::Rejected)?;
        if !paralysis {
            if let Some(expected) = protection
                .equipment
                .iter()
                .find(|gear| gear.actor == effect.target)
            {
                let (equipment_authority, current, charges) = owner
                    .read_charge_protection(tx, *target_session, digest)
                    .await
                    .map_err(|_| SpellCastDisposition::Rejected)?;
                if current != expected.snapshot {
                    return Err(SpellCastDisposition::Rejected);
                }
                if let Some((_, items)) = protection
                    .spends
                    .iter()
                    .find(|(ordinal, _)| *ordinal == effect.sub_ordinal)
                    && !crate::spell::actor_conditions::ruse_dodges(
                        runtime,
                        effect.target,
                        target_state,
                        batch.occurrence.id.as_bytes(),
                        u64::from(effect.sub_ordinal),
                    )
                {
                    if let Some(write) = charge_writes
                        .iter_mut()
                        .find(|write| write.session == *target_session)
                    {
                        write.items.extend(items);
                    } else {
                        charge_writes.push(SpellChargeWrite {
                            authority: equipment_authority,
                            charges,
                            items: items.clone(),
                            hit: (batch.command, effect.sub_ordinal, binding),
                            session: *target_session,
                        });
                    }
                }
            } else if !storage::unarmoured_pvp_target_in_transaction(tx, &facts)
                .await
                .map_err(|_| SpellCastDisposition::Rejected)?
            {
                return Err(SpellCastDisposition::Rejected);
            }
        }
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
        pvp_locks.extend(harm_locks(
            &facts,
            (batch.caster, batch.command.game_session_id()),
            (effect.target, *target_session),
        ));
    }
    player.pvp_locks = pvp_locks;
    Ok(charge_writes)
}

#[path = "pvp_live_locks.rs"]
mod locks;
#[cfg(test)]
pub(super) use locks::lock_mut;
pub(super) use locks::{
    PvpBlocker, logout_blocked, logout_deadline, publish_imbuement_fight, pz_blocked, record_hit,
    tracked,
};

#[cfg(test)]
pub(super) mod faults {
    use std::cell::RefCell;
    use tokio::sync::oneshot;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Point {
        ImpactHolderBusy,
        FreshImpactBusy,
        SwingHolderBusy,
        BeforeCommit,
        AfterCommit,
        RecoveryRuntimeWait,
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
    pub(in crate::gameplay_transport) fn take(point: Point) -> bool {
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

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum EquipmentCheckpoint {
        Selection,
        DrainStaged,
        PreSwing,
        Impact,
        Commit,
    }

    type Pause = (
        EquipmentCheckpoint,
        oneshot::Sender<()>,
        oneshot::Receiver<()>,
    );

    thread_local! {
        static EQUIPMENT_PAUSE: RefCell<Option<Pause>> = const { RefCell::new(None) };
    }

    pub(in crate::gameplay_transport) fn pause_equipment(
        checkpoint: EquipmentCheckpoint,
    ) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached, arrived) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        EQUIPMENT_PAUSE.with_borrow_mut(|pause| {
            assert!(
                pause.is_none(),
                "previous equipment checkpoint was never consumed"
            );
            *pause = Some((checkpoint, reached, paused));
        });
        (arrived, resume)
    }

    pub(in crate::gameplay_transport) async fn equipment_read(checkpoint: EquipmentCheckpoint) {
        let pause = EQUIPMENT_PAUSE
            .with_borrow_mut(|pause| pause.take_if(|(pending, _, _)| *pending == checkpoint));
        if let Some((_, reached, paused)) = pause {
            let _ = reached.send(());
            let _ = paused.await;
        }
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

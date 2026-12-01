//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment::{self, EquipmentAuthority, EquipmentSnapshot};
use crate::durability::spell_owner_commit::SpellLane;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, StagedSpellBatch};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;
use std::sync::Arc;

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
        tx,
        root,
        authority,
        runtime,
        states,
        room,
        objects,
        actor,
        target,
        modes,
        PvpDamage::Spell,
    )
    .await
    .map_err(|_| SpellCastDisposition::TargetIllegal)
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
        PvpDamage::Field(destination),
    )
    .await
    .map_err(|_| SpellCastDisposition::TargetIllegal)
}

#[derive(Clone, Copy)]
enum PvpDamage {
    Spell,
    Field(crate::foundation::MovementLocalPosition),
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
    damage: PvpDamage,
) -> Result<storage::LivePvpFacts, PvpRefusal> {
    let field_destination = match damage {
        PvpDamage::Field(position) => Some(position),
        _ => None,
    };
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
    check_player_legality(
        &facts,
        (
            source.character_facts().level,
            state.character_facts().level,
        ),
        (source_tile.qualified_tile(), target_tile.qualified_tile()),
        modes,
        field_destination.is_some(),
    )?;
    if matches!(damage, PvpDamage::Spell)
        && !storage::unarmoured_pvp_target_in_transaction(tx, &facts).await?
    {
        return Err(reject());
    }
    Ok(facts)
}

fn check_player_legality(
    facts: &storage::LivePvpFacts,
    levels: (u32, u32),
    tiles: (
        &crate::content::QualifiedSpellTile,
        &crate::content::QualifiedSpellTile,
    ),
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    field: bool,
) -> Result<(), PvpRefusal> {
    let a = PvpActor {
        level: levels.0,
        in_protection_zone: tiles.0.flags().protection_zone,
        on_no_pvp_tile: tiles.0.no_pvp_zone(),
        post_login_immune: facts.post_login_immune,
        black_skull: facts.actor_black,
        secure_mode: modes.modes.secure,
        // Field contact is incidental damage, independent of the caster's fight modes.
        // The common legality check still enforces black-skull and relation rules.
        expert_mode: if field {
            oteryn_gameplay_combat_rules::pvp::ExpertMode::RedFist
        } else {
            // A newly committed black skull removes Red Fist before its state refresh.
            super::pvp_expert::effective_mode(modes.expert, facts.actor_black)
        },
    };
    let t = PvpTarget {
        level: levels.1,
        in_protection_zone: tiles.1.flags().protection_zone,
        on_no_pvp_tile: tiles.1.no_pvp_zone(),
        marked: facts.marked,
    };
    check_pvp_legality(facts.world, &a, &t, &facts.relation).map_err(|_| PvpRefusal::Illegal)
}

#[derive(PartialEq, Eq)]
pub(super) struct PvpSwingObservation {
    actors: storage::PvpActorObservation,
    source_tile: crate::durability::native_world_read::CombatTileObservation,
    target_tile: crate::durability::native_world_read::CombatTileObservation,
    levels: (u32, u32),
    pub(super) target_session: GameSessionId,
    intent: super::attack::PvpCombatIntent,
    digest: [u8; 32],
    trades: [super::player_trade::CombatTradeObservation; 2],
    generations: [u64; 2],
}

#[derive(Debug, Clone)]
pub(super) struct PvpSwingTarget {
    pub(super) black: bool,
    pub(super) equipment: Option<Arc<EquipmentSnapshot>>,
}

pub(super) struct PvpSwingProtection {
    pub(super) target: PvpSwingTarget,
    pub(super) spends: BTreeSet<[u8; 16]>,
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    claim: Arc<tokio::sync::Mutex<()>>,
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
    digest: [u8; 32],
    expired_equipment_of: Option<GameSessionId>,
    ordinal: u16,
    binding: [u8; 32],
}
struct PvpCommit<'a> {
    lane: &'a SpellLane,
    hit: Option<PendingPvpHit>,
    commit_called: bool,
}

impl PvpCommit<'_> {
    fn attempt(&self) -> Result<&PendingPvpHit, DurabilityError> {
        self.hit.as_ref().ok_or(DurabilityError::InvalidStoredState)
    }

    fn take(&mut self) -> Result<PendingPvpHit, DurabilityError> {
        self.hit.take().ok_or(DurabilityError::InvalidStoredState)
    }
}

impl Drop for PvpCommit<'_> {
    fn drop(&mut self) {
        if let Some(hit) = self.hit.take() {
            self.lane.park_detached_attempt(Box::new(
                super::actor_spell::native_combat_cast::UnresolvedSpellCommit::Pvp(Box::new(hit)),
            ));
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn observe_pvp_swing(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        (actor, session): (ExactActorRef, GameSessionId),
        target: ExactActorRef,
        intent: super::attack::PvpCombatIntent,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<PvpSwingObservation> {
        use crate::durability::native_world_read::observe_combat_tile;
        if actor == target
            || states.is_dead(actor)
            || states.is_dead(target)
            || runtime.is_tibiadrome(actor)
            || runtime.is_tibiadrome(target)
            || runtime.actor_staff_visibility(actor).ok()?.0
            || runtime.actor_staff_visibility(target).ok()?.0
        {
            return None;
        }
        let source = states.get(runtime, actor, session)?;
        let (_, target_session, _) = states.actors.iter().find(|(a, _, _)| *a == target)?;
        let defender = states.get(runtime, target, *target_session)?;
        let conditions = runtime.actor_conditions(actor, Some(session)).ok()?;
        if source.vitals().health == 0
            || defender.vitals().health == 0
            || source
                .owned_conditions()
                .attack_target_gate(now.get())
                .is_err()
            || conditions.attack_target_gate(now.get()).is_err()
            || states.player_hidden_from(runtime, actor, target, now)
        {
            return None;
        }
        let from = runtime.read_actor_position(actor).ok()?.position();
        let to = runtime.read_actor_position(target).ok()?.position();
        if !super::attack::sees(from, to) {
            return None;
        }
        Some(PvpSwingObservation {
            actors: storage::observe_pvp_actors(
                runtime,
                (actor, session),
                (target, *target_session),
            )?,
            source_tile: observe_combat_tile(room, runtime, objects, from).ok()?,
            target_tile: observe_combat_tile(room, runtime, objects, to).ok()?,
            levels: (
                source.character_facts().level,
                defender.character_facts().level,
            ),
            target_session: *target_session,
            intent,
            digest: runtime.content_pin().server_artifact_digest(),
            generations: [
                states.cooldown_transport_generation(actor, session),
                states.cooldown_transport_generation(target, *target_session),
            ],
            trades: self
                .states
                .player_trades
                .observe_for_combat([session, *target_session])?,
        })
    }

    async fn read_pvp_swing_facts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &item_tx::PvpItemAuthority,
        room: &QualifiedNativeEntryRoom,
        observed: &PvpSwingObservation,
    ) -> Result<storage::LivePvpFacts, PvpRefusal> {
        use crate::durability::native_world_read::{
            NativeWorldReadError, read_observed_combat_tile,
        };
        let refusal = |error| match error {
            NativeWorldReadError::Items(error) => error.into(),
            _ => PvpRefusal::Illegal,
        };
        let source = read_observed_combat_tile(tx, authority, room, &observed.source_tile)
            .await
            .map_err(refusal)?;
        let target = read_observed_combat_tile(tx, authority, room, &observed.target_tile)
            .await
            .map_err(refusal)?;
        let facts = storage::read_observed_pvp_in_transaction(
            tx,
            self.root,
            authority,
            &observed.actors,
            observed.generations,
        )
        .await?;
        check_player_legality(
            &facts,
            observed.levels,
            (&source, &target),
            observed.intent.modes,
            false,
        )?;
        Ok(facts)
    }

    /// Selection, preflight and landing share the source-fenced legality and
    /// equipment read. The physical owner validates the observation on return.
    pub(super) async fn pvp_target_legal(
        &self,
        room: &QualifiedNativeEntryRoom,
        observed: &PvpSwingObservation,
        command: CommandRef,
    ) -> Result<Option<PvpSwingTarget>, DurabilityError> {
        let Some(fence) = self.pvp_gameplay_fence(command.game_session_id()).await? else {
            return Ok(None);
        };
        #[cfg(test)]
        if faults::take(faults::Point::ImpactHolderBusy) {
            return Err(DurabilityError::RootUnavailable);
        }
        let pass = self.root.try_issue_semantic_pass()?;
        let mut context = (self, observed);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, observed) = ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let result = async {
                    let authority = item_tx::assert_pvp_item_authority_in_transaction(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        observed.digest,
                    )
                    .await?;
                    let facts = owner
                        .read_pvp_swing_facts(&mut tx, &authority, room, observed)
                        .await?;
                    let equipment =
                        if storage::unarmoured_pvp_target_in_transaction(&mut tx, &facts).await? {
                            None
                        } else {
                            let (_, equipment, _) = owner
                                .read_charge_protection(
                                    &mut tx,
                                    observed.target_session,
                                    observed.digest,
                                )
                                .await?;
                            Some(Arc::new(equipment))
                        };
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

    async fn pvp_gameplay_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        DurabilityError,
    > {
        use crate::durability::character_authority::CharacterAuthorityError;
        self.root
            .observe_current_gameplay_fence(self.character, session, false)
            .await
            .map_err(|error| match error {
                CharacterAuthorityError::Unavailable(error) => error,
                _ => DurabilityError::CommitRejected,
            })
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

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pvp_swing(
        &self,
        mut runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        mut states: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        room: &QualifiedNativeEntryRoom,
        observed: &PvpSwingObservation,
        claim: Arc<tokio::sync::Mutex<()>>,
        batch: OwnerCombatBatch,
        ordinal: u16,
        protection: PvpSwingProtection,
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
        let target_character = *lease.character_id().as_bytes();
        let effect_ordinal = effect.sub_ordinal;
        let Ok(mut physical) = runtime.stage_pvp_swing_batch(&batch, ordinal) else {
            return Err(DurabilityError::RootUnavailable);
        };
        if !physical.will_apply() {
            return Ok(false);
        }
        let Ok(mut player) =
            super::actor_spell::stage_player_batch_with_attack(&runtime, &states, &batch, &damage)
        else {
            return Err(DurabilityError::RootUnavailable);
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
            return Err(DurabilityError::RootUnavailable);
        }
        drop(states);
        drop(runtime);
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
            claim,
            batch,
            physical,
            player,
            target_character,
            digest: observed.digest,
            expired_equipment_of: None,
            ordinal,
            binding,
        };
        let command = hit.batch.command;
        let mut window = PvpCommit {
            lane: &self.spell_lane,
            hit: Some(hit),
            commit_called: false,
        };
        // Dropping the window on cancellation retains the exact physical reservation.
        let mut context = (self, &mut window, observed);
        let result = async {
            let Some(fence) = self.pvp_gameplay_fence(command.game_session_id()).await? else {
                return Ok(false);
            };
            let pass = self.root.try_issue_semantic_pass()?;
            pass.run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, window, observed) = ctx;
                    let mut tx = item_tx::begin_field_owner_transaction(holder, deadline).await?;
                    let hit = window.attempt()?;
                    let authority = match item_tx::assert_pvp_item_authority_in_transaction(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        hit.batch.command,
                        observed.digest,
                    )
                    .await
                    .map_err(PvpRefusal::from)
                    {
                        Ok(authority) => authority,
                        Err(PvpRefusal::Illegal) => return Ok(false),
                        Err(PvpRefusal::Unavailable(error)) => return Err(error),
                    };
                    let facts = match owner
                        .read_pvp_swing_facts(&mut tx, &authority, room, observed)
                        .await
                    {
                        Ok(facts) => facts,
                        Err(PvpRefusal::Illegal) => return Ok(false),
                        Err(PvpRefusal::Unavailable(error)) => return Err(error),
                    };
                    if facts.target_black != protection.target.black {
                        return Err(DurabilityError::Unavailable);
                    }
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    let target_session = observed.target_session;
                    if let Some(expected) = &protection.target.equipment {
                        let digest = observed.digest;
                        let (equipment_authority, current, charges) = match owner
                            .read_charge_protection(&mut tx, target_session, digest)
                            .await
                        {
                            Ok(equipment) => equipment,
                            Err(PvpRefusal::Illegal) => return Ok(false),
                            Err(PvpRefusal::Unavailable(error)) => return Err(error),
                        };
                        if &current != expected.as_ref() {
                            return Err(DurabilityError::Unavailable);
                        }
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
                            window
                                .hit
                                .as_mut()
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .expired_equipment_of = Some(target_session);
                        }
                    } else if !storage::unarmoured_pvp_target_in_transaction(&mut tx, &facts)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    window
                        .hit
                        .as_mut()
                        .ok_or(DurabilityError::InvalidStoredState)?
                        .player
                        .pvp_locks = vec![
                        (
                            source,
                            source_session,
                            !facts.relation.target_aggressor_of_actor,
                        ),
                        (target, target_session, false),
                    ];
                    let hit = window.attempt()?;
                    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
                    let damage = hit
                        .player
                        .health_receipt(target, effect_ordinal)
                        .ok_or(DurabilityError::Unavailable)?;
                    let damage = u32::try_from(damage.health_before - damage.health_after)
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if let Err(refusal) = storage::record_pvp_swing_harm_in_transaction(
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
                    // All potentially blocking writes have completed. Re-prove
                    // this exact physical attempt before authorizing COMMIT.
                    {
                        let busy = |_| DurabilityError::RootUnavailable;
                        let runtime = owner.runtime.try_lock().map_err(busy)?;
                        let states = owner.states.spell_states.try_lock().map_err(busy)?;
                        let objects = owner.door.try_lock().map_err(busy)?;
                        let attack = owner.states.attack.try_lock().map_err(busy)?;
                        let now = owner.owner_now();
                        let now = hit.batch.now_us.map_or(now, |at| at.max(now));
                        if owner
                            .observe_pvp_swing(
                                &runtime,
                                &states,
                                room,
                                &objects,
                                (source, source_session),
                                target,
                                attack.pvp_intent(source, source_session),
                                now,
                            )
                            .as_ref()
                            != Some(*observed)
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        check_owner_batch(&runtime, &states, &hit.physical, Some(&hit.player))
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
                    #[cfg(test)]
                    if faults::take(faults::Point::BeforeCommit) {
                        return Err(DurabilityError::Unavailable);
                    }
                    window.commit_called = true;
                    storage::commit_pvp_swing_transaction(tx.into_inner(), deadline).await?;
                    Ok(true)
                })
            })
            .await
        }
        .await;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !matches!(result, Ok(true)) {
            if (!window.commit_called
                || matches!(
                    result,
                    Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout)
                ))
                && runtime
                    .release_definitely_uncommitted_spell_batch(&window.attempt()?.physical)
                    .is_ok()
            {
                window.take()?;
                return result;
            }
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        #[cfg(test)]
        if faults::take(faults::Point::AfterCommit) {
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        let Ok(checked) = check_owner_batch(
            &runtime,
            &states,
            &window.attempt()?.physical,
            Some(&window.attempt()?.player),
        ) else {
            return Err(DurabilityError::CommitOutcomeUnknown);
        };
        let hit = window.take()?;
        Ok(self.install_pvp_hit(&mut runtime, &mut states, hit, checked))
    }

    pub(super) async fn resolve_pvp_hit(&self, hit: PendingPvpHit) -> Result<(), DurabilityError> {
        let command = hit.batch.command;
        let mut window = PvpCommit {
            lane: &self.spell_lane,
            hit: Some(hit),
            commit_called: true,
        };
        // Claim the same queued impact as the normal landing path. A
        // receipt install cannot race a second landing or its training.
        let _claim = Arc::clone(&window.attempt()?.claim)
            .try_lock_owned()
            .map_err(|_| DurabilityError::RootUnavailable)?;
        let Ok(Some(fence)) = self
            .current_quest_fence_durable(command.game_session_id())
            .await
        else {
            return Err(DurabilityError::Unavailable);
        };
        let Ok(pass) = self.root.try_issue_semantic_pass() else {
            return Err(DurabilityError::Unavailable);
        };
        let mut context = (self, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, window) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let hit = window.attempt()?;
                    let authority = item_tx::assert_pvp_item_authority_in_transaction(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        hit.digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let committed = storage::pvp_swing_receipt_matches_in_transaction(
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
        let mut attack = self.states.attack.lock().await;
        let hit = window.attempt()?;
        let Some(effect) = hit.batch.effects.first() else {
            return Err(DurabilityError::Unavailable);
        };
        let crate::spell::combat_batch::OwnerCombatChange::Damage { magnitude, .. } =
            &effect.change
        else {
            return Err(DurabilityError::Unavailable);
        };
        let (target, ordinal, magnitude) = (effect.target, hit.ordinal, *magnitude);
        match result {
            Ok(true) => {
                let Ok(checked) =
                    check_owner_batch(&runtime, &states, &hit.physical, Some(&hit.player))
                else {
                    return Err(DurabilityError::Unavailable);
                };
                let hit = window.take()?;
                if self.install_pvp_hit(&mut runtime, &mut states, hit, checked) {
                    attack.reconcile_pvp_impact(command, ordinal, target, Some(magnitude));
                    states.owner_wake.notify_one();
                }
            }
            Ok(false) => {
                if runtime
                    .release_definitely_uncommitted_spell_batch(&hit.physical)
                    .is_ok()
                {
                    window.take()?;
                    attack.reconcile_pvp_impact(command, ordinal, target, None);
                } else {
                    return Err(DurabilityError::Unavailable);
                }
            }
            Err(error) => return Err(error),
        }
        Ok(())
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
        if applied && let Some(session) = hit.expired_equipment_of {
            self.states.tutorial_sessions.inventory_changed(session);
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
        ImpactHolderBusy,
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

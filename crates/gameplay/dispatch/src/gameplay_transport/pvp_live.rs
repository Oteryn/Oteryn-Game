//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::actor_spell::native_combat_cast::CastReads;
use super::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_committed_owner_batch, install_owner_batch,
    },
    attack::HitModifiers,
    owner_copy::{Part, Whose},
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment::{self, EquipmentAuthority, EquipmentSnapshot};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::GameSessionId;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, MovementLocalPosition, MovementPositionSnapshot,
    StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, WorldPvpType, check_pvp_legality};
use oteryn_gameplay_durability::durability::native_world_read::{
    NativeWorldReadError, PreparedProjectileMap,
};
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
    skull_permits_spell(spell, has_attacked_creature) || black_skull_is_clear(tx, authority).await
}

/// The part of [`skull_allows_spell`] that needs no database read.
pub(super) fn skull_permits_spell(
    spell: &crate::spell::SpellDefinition,
    has_attacked_creature: bool,
) -> bool {
    !spell.aggressive || (spell.range_tiles.is_some_and(|range| range > 0) && has_attacked_creature)
}

/// Whether the caster has no black skull. A failed read counts as a skull.
pub(super) async fn black_skull_is_clear(
    tx: &mut Transaction<'_, Postgres>,
    authority: &item_tx::SpellItemAuthority,
) -> bool {
    matches!(
        storage::read_current_black_skull_in_transaction(tx, authority).await,
        Ok(false)
    )
}

pub(super) const POISON_ARROW_CONDITION: &str = "oteryn:weapon.poison_arrow";
/// The damage over time that a hit of a player's creature leaves on another player.
const SUMMON_HIT_CONDITION: &str = "oteryn:creature.summon_hit";

/// Damage over time that a weapon or a creature of a player left on another player.
pub(super) fn is_player_hit(
    provenance: &oteryn_gameplay_foundation::foundation::condition::ConditionProvenance<String>,
) -> bool {
    provenance.source_kind == crate::foundation::ConditionSourceKind::Player
        && [POISON_ARROW_CONDITION, SUMMON_HIT_CONDITION]
            .contains(&provenance.definition_key.as_str())
}

/// The condition that a hit of a player's creature leaves on another player, as a condition of
/// that player: its ticks are dealt by the owner of the poison arrow's.
pub(super) fn summon_hit_condition(
    definition: &crate::foundation::ConditionDefinition,
) -> Option<crate::foundation::ConditionDefinition> {
    use crate::foundation::{ConditionDefinition, ConditionValues};
    let revision = definition.revision();
    match definition.values() {
        // That owner deals no agony.
        ConditionValues::Agony { .. } | ConditionValues::AgonyRamp { .. } => None,
        ConditionValues::DamageSchedule { element } => ConditionDefinition::new_damage_schedule(
            SUMMON_HIT_CONDITION,
            revision,
            element,
            definition.source_damage_schedule()?.clone(),
        ),
        values @ (ConditionValues::DamageOverTime { .. }
        | ConditionValues::DamageSequence { .. }) => {
            ConditionDefinition::new(SUMMON_HIT_CONDITION, revision, values)
        }
        _ => Some(definition.clone()),
    }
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
    pvp: SpellPvp<'_>,
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    let source = (actor, authority.game_session_id());
    let read = pvp
        .reads
        .legal(runtime, states, room, objects, source, target, pvp.modes);
    #[cfg(test)]
    super::rune_use_bridge::test_faults::count_pair_read(read.is_some());
    match read {
        Some(read) => read,
        None => match PreparedPvpTarget::capture(runtime, states, room, objects, source, target) {
            None => Err(PvpRefusal::Illegal),
            Some(_) if authority.note_missing_player() => Err(PvpRefusal::Illegal),
            Some(target) => {
                target
                    .legal_in_transaction(tx, root, authority, room, pvp.modes)
                    .await
            }
        },
    }
    .map_err(|_| SpellCastDisposition::TargetIllegal)
}

/// The caster's fight modes, and the players its transaction has already read.
#[derive(Clone, Copy)]
pub(super) struct SpellPvp<'a> {
    pub(super) modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    pub(super) reads: &'a PvpPairReads,
}

/// What the PvP rule reads from the database for one source and target. A tile is
/// (protection zone, no-PvP zone).
#[derive(Clone)]
struct PvpPairFacts {
    live: storage::LivePvpFacts,
    source_tile: (bool, Option<bool>),
    target_tile: (bool, Option<bool>),
}

/// ARCH-SPELL-LOCK-2 §1.5: pairs read in the cast's own transaction before it took the Channel
/// guards. A pair whose players changed since is noted for another round, else read in place.
#[derive(Default)]
pub(super) struct PvpPairReads(Vec<(PreparedPvpTarget, PvpPairFacts)>);

impl PvpPairReads {
    /// The players other than the source that stand where the cast can hit.
    pub(super) fn plan(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        hits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Vec<PreparedPvpTarget> {
        states
            .actors
            .iter()
            .filter(|(actor, _, _)| {
                runtime
                    .read_actor_position(*actor)
                    .is_ok_and(|at| hits(at.position()))
            })
            .filter_map(|(actor, _, _)| {
                PreparedPvpTarget::capture(runtime, states, room, objects, source, *actor)
            })
            .collect()
    }

    pub(super) async fn read(
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        planned: Vec<PreparedPvpTarget>,
    ) -> Result<Self, DurabilityError> {
        let mut pairs = Vec::with_capacity(planned.len());
        for target in planned {
            match target.read_facts(tx, root, authority, room).await {
                Ok(facts) => pairs.push((target, facts)),
                // A failed statement ends the transaction; any other refusal is left to the
                // guarded read.
                Err(PvpRefusal::Unavailable(error @ DurabilityError::Database(_))) => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        Ok(Self(pairs))
    }

    #[allow(clippy::too_many_arguments)]
    fn legal(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        target: ExactActorRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Option<Result<storage::LivePvpFacts, PvpRefusal>> {
        let (prepared, facts) = self
            .0
            .iter()
            .find(|(prepared, _)| prepared.source == source && prepared.target.0 == target)?;
        prepared
            .current_for(runtime, states, room, objects)
            .then(|| prepared.judge(facts.clone(), modes))
    }
}

#[derive(Debug)]
pub(super) enum PvpRefusal {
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

pub(super) struct PreparedPvpTarget {
    actors: storage::LivePvpActors,
    map: PreparedProjectileMap,
    source: (ExactActorRef, GameSessionId),
    target: (ExactActorRef, GameSessionId),
    positions: (MovementPositionSnapshot, MovementPositionSnapshot),
    levels: (u32, u32),
    digest: [u8; 32],
}

fn pvp_participants(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    source: (ExactActorRef, GameSessionId),
    target: (ExactActorRef, GameSessionId),
) -> Option<(
    (MovementPositionSnapshot, MovementPositionSnapshot),
    (u32, u32),
)> {
    if source.0 == target.0
        || [source.0, target.0].into_iter().any(|actor| {
            states.is_dead(actor)
                || runtime.is_tibiadrome(actor)
                || runtime
                    .actor_staff_visibility(actor)
                    .is_ok_and(|flags| flags.0)
        })
    {
        return None;
    }
    let source_state = states.get(runtime, source.0, source.1)?;
    let target_state = states.get(runtime, target.0, target.1)?;
    let from = runtime.read_actor_position(source.0).ok()?;
    let to = runtime.read_actor_position(target.0).ok()?;
    (target_state.vitals().health != 0 && super::attack::sees(from.position(), to.position()))
        .then_some((
            (from, to),
            (
                source_state.character_facts().level,
                target_state.character_facts().level,
            ),
        ))
}

impl PreparedPvpTarget {
    pub(super) fn capture(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
        source: (ExactActorRef, GameSessionId),
        target_actor: ExactActorRef,
    ) -> Option<Self> {
        let (_, target_session, _) = states.actors.iter().find(|(actor, session, _)| {
            *actor == target_actor && states.get(runtime, *actor, *session).is_some()
        })?;
        let target = (target_actor, *target_session);
        let (positions, levels) = pvp_participants(runtime, states, source, target)?;
        Some(Self {
            actors: storage::LivePvpActors::capture(
                runtime, source.0, source.1, target.0, target.1,
            )?,
            map: PreparedProjectileMap::new(room, runtime, objects).ok()?,
            source,
            target,
            positions,
            levels,
            digest: runtime.content_pin().server_artifact_digest(),
        })
    }

    pub(super) fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        objects: &LocalObjectRuntime,
    ) -> bool {
        self.map.current_for(room, runtime, objects)
            && self.actors.matches_current(runtime, self.source.1)
            && pvp_participants(runtime, states, self.source, self.target)
                == Some((self.positions, self.levels))
    }

    async fn legal_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, PvpRefusal> {
        let facts = self.read_facts(tx, root, authority, room).await?;
        self.judge(facts, modes)
    }

    async fn read_facts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        root: &crate::durability::DurabilityRoot,
        authority: &item_tx::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<PvpPairFacts, PvpRefusal> {
        let refusal = |error| match error {
            NativeWorldReadError::Items(error) => PvpRefusal::from(error),
            _ => PvpRefusal::Illegal,
        };
        let source_tile = self
            .map
            .read_geometry(tx, authority, room, self.positions.0.position())
            .await
            .map_err(refusal)?
            .ok_or(PvpRefusal::Illegal)?;
        let target_tile = self
            .map
            .read_geometry(tx, authority, room, self.positions.1.position())
            .await
            .map_err(refusal)?
            .ok_or(PvpRefusal::Illegal)?;
        let live = storage::read_prepared_live_pvp(tx, root, authority, &self.actors).await?;
        Ok(PvpPairFacts {
            live,
            source_tile: (
                source_tile.flags().protection_zone,
                source_tile.no_pvp_zone(),
            ),
            target_tile: (
                target_tile.flags().protection_zone,
                target_tile.no_pvp_zone(),
            ),
        })
    }

    fn judge(
        &self,
        read: PvpPairFacts,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<storage::LivePvpFacts, PvpRefusal> {
        let PvpPairFacts {
            live: facts,
            source_tile,
            target_tile,
        } = read;
        let a = PvpActor {
            level: self.levels.0,
            in_protection_zone: source_tile.0,
            on_no_pvp_tile: source_tile.1,
            post_login_immune: facts.post_login_immune,
            black_skull: facts.actor_black,
            secure_mode: modes.modes.secure,
            // A newly committed black skull removes Red Fist before its state refresh.
            expert_mode: super::pvp_expert::effective_mode(modes.expert, facts.actor_black),
        };
        let t = PvpTarget {
            level: self.levels.1,
            in_protection_zone: target_tile.0,
            on_no_pvp_tile: target_tile.1,
            marked: facts.marked,
        };
        check_pvp_legality(facts.world, &a, &t, &facts.relation)
            .map_err(|_| PvpRefusal::Illegal)?;
        Ok(facts)
    }
}

pub(super) struct StagedPvpEquipment {
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    equipment: EquipmentSnapshot,
    charges: Option<CombatCharges>,
}

impl StagedPvpEquipment {
    pub(super) fn matches_runtime(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
    ) -> bool {
        let binding = runtime.binding();
        self.actor == target
            && self.fence.runtime_scope == binding.runtime_scope()
            && self.fence.scope_ownership_generation == binding.scope_generation()
            && self.equipment.content_digest == runtime.content_pin().server_artifact_digest()
            && runtime
                .bound_attacker_lease(target, self.fence.game_session_id)
                .is_ok_and(|lease| {
                    lease.generation() == self.fence.character_lease_generation
                        && lease.character_id().as_bytes() == self.fence.character_id.as_bytes()
                })
    }
}

pub(super) struct PvpSwingTarget<'a> {
    pub(super) black: bool,
    /// The attacker's fence of the read. The hit's transaction proves it again.
    fence: CurrentCharacterItemFence,
    equipment: &'a StagedPvpEquipment,
}

impl PvpSwingTarget<'_> {
    pub(super) fn charges(&self) -> Option<&CombatCharges> {
        self.equipment.charges.as_ref()
    }
}

pub(super) struct PvpSwingProtection<'h, 'a> {
    pub(super) leech: Option<&'h crate::spell::delayed_execution::SpellLeechTarget>,
    pub(super) target: PvpSwingTarget<'a>,
    pub(super) spends: BTreeSet<[u8; 16]>,
    pub(super) block: Option<super::attack::PvpBlock>,
}

/// What the transaction of a staged hit reads besides the hit itself.
pub(super) struct PvpSwingWrite<'a> {
    target: PvpSwingTarget<'a>,
    spends: BTreeSet<[u8; 16]>,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    player: (ExactActorRef, GameSessionId),
    effect_ordinal: u16,
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
    digest: [u8; 32],
    expired_equipment_of: Option<GameSessionId>,
    modifiers: HitModifiers,
    impact_position: Option<MovementLocalPosition>,
    block: Option<super::attack::PvpBlock>,
    ordinal: u16,
    binding: [u8; 32],
}

/// See [`ComposedFreshAdmission::pvp_swing_copies`].
#[must_use]
pub(super) struct HitCopies<'a> {
    _written: [super::owner_copy::Writing<'a>; 2],
    /// The list of the target, which knows the charges of worn items too.
    carried: Option<(
        &'a super::channel_journal::ChannelJournal,
        crate::domain::CharacterId,
    )>,
}

impl HitCopies<'_> {
    fn forget_carried(&self) {
        if let Some((journal, target)) = self.carried {
            journal.forget_carried(target);
        }
    }
}

impl Drop for HitCopies<'_> {
    /// A read that began before the hit was settled may have found the charges as they were.
    fn drop(&mut self) {
        self.forget_carried();
    }
}

impl PendingPvpHit {
    /// The HP the staged hit takes from its target. A mana shield absorbs its own part first.
    pub(super) fn target_health_loss(&self) -> Option<std::num::NonZeroU64> {
        use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
        let effect = self.batch.effects.first()?;
        self.player
            .health_receipt(effect.target, effect.sub_ordinal)?
            .committed_health_loss()
    }
}

/// The other player that a target selection names, if it names one.
pub(super) fn selected_player(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    named: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Option<ExactActorRef> {
    runtime
        .visible_players_and_npcs()
        .players
        .iter()
        .find(|player| {
            player.actor.placement_identity() == named.identity
                && player.generation == named.generation
        })
        .map(|player| player.actor)
        .filter(|player| *player != actor)
}

pub(super) fn selection_refusal(
    error: &DurabilityError,
) -> oteryn_protocol_oteryn::refusal_detail::RefusalDetail {
    if retryable_pvp(error) {
        oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Busy
    } else {
        super::pvp_expert::root_refusal(error)
    }
}

/// The window owns the hit from here: dropping it parks the hit in the lane.
pub(super) fn open_pvp_window(
    permit: &mut SpellLanePermit,
    hit: PendingPvpHit,
) -> SpellCommitWindow<'_, PendingPvpHit> {
    permit.open_commit_window(hit, park)
}
fn park(hit: PendingPvpHit) -> Box<dyn std::any::Any + Send> {
    Box::new(super::actor_spell::native_combat_cast::UnresolvedSpellCommit::Pvp(Box::new(hit)))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A source-fenced transaction is also used for target selection: no receipt or damage there.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn read_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
        #[cfg(test)] checkpoint: faults::EquipmentCheckpoint,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        #[cfg(test)]
        faults::equipment_read(checkpoint).await;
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
        let fence = fence.item_fence();
        #[cfg(test)]
        if faults::take(faults::Point::ImpactHolderBusy) {
            return Err(DurabilityError::RootNotReady);
        }
        let pass = (match self
            .root
            .checkout_players_pass(&prepared.actors.characters())
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let mut context = (self, permit, room, prepared, equipment);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit, room, prepared, equipment) = ctx;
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
                        &fence,
                        command,
                        prepared.digest,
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
                    let facts = prepared
                        .legal_in_transaction(&mut tx, owner.root, &authority, room, modes)
                        .await?;
                    let equipment = staged;
                    if !facts.matches_equipment_fence(&equipment.fence) {
                        return Err(PvpRefusal::Unavailable(DurabilityError::RootNotReady));
                    }
                    character_equipment::check_combat_equipment_revisions(
                        &mut tx,
                        &equipment.equipment,
                    )
                    .await
                    .map_err(PvpRefusal::Unavailable)?;
                    if !equipment.equipment.items.is_empty() && equipment.charges.is_none() {
                        return Err(PvpRefusal::Illegal);
                    }
                    Ok(PvpSwingTarget {
                        black: facts.target_black,
                        fence,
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

    /// Reads the rows of the worn items that have charges. No equip in memory moves one of these.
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
        // The hit is decided from what the target wears. Its write compares the rows with that,
        // so it comes after the save of a new gear.
        self.states.owes_worn(session);
        let read = self.states.owner_copies.worn_read(read);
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

    /// The part of a PvP hit that needs the Channel guards: stages the hit and reserves both
    /// players. The reservation keeps their staged state until the hit resolves, so
    /// [`Self::commit_pvp_swing`] writes it with only the physical lane held. `None` is a hit
    /// that cannot land; it reserves nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stage_pvp_swing<'a>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        batch: OwnerCombatBatch,
        ordinal: u16,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        protection: PvpSwingProtection<'_, 'a>,
        damage: crate::spell::cast::PreparedWheelAttackHit,
        conditions: Vec<(
            crate::foundation::ConditionDefinition,
            oteryn_simulation_determinism::DecisionOccurrenceId,
        )>,
        modifiers: HitModifiers,
    ) -> Option<(PendingPvpHit, PvpSwingWrite<'a>)> {
        let effect = batch.effects.first()?;
        let (target, effect_ordinal) = (effect.target, effect.sub_ordinal);
        let target_session = states
            .actors
            .iter()
            .find(|(actor, _, _)| *actor == target)?
            .1;
        let lease = runtime.bound_attacker_lease(target, target_session).ok()?;
        let target_character = *lease.character_id().as_bytes();
        let mut physical = runtime.stage_pvp_swing_batch(&batch, ordinal).ok()?;
        if !physical.will_apply() {
            return None;
        }
        let mut player =
            super::actor_spell::stage_player_batch_with_attack(runtime, states, &batch, &damage)
                .ok()?;
        if let Some(leech) = protection.leech {
            player
                .stage_pvp_swing_leech(runtime, &physical, leech)
                .ok()?;
        }
        for (definition, occurrence) in &conditions {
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
            return None;
        }
        let mut binding = Sha256::new();
        binding.update(format!("{batch:?}").as_bytes());
        for item in &protection.spends {
            binding.update(item);
        }
        for (definition, occurrence) in conditions {
            binding.update(format!("{definition:?}{occurrence:?}").as_bytes());
        }
        let binding = binding.finalize().into();
        let hit = PendingPvpHit {
            batch,
            physical,
            player,
            target_character,
            digest: runtime.content_pin().server_artifact_digest(),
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
        Some((
            hit,
            PvpSwingWrite {
                target: protection.target,
                spends: protection.spends,
                modes,
                player: (target, target_session),
                effect_ordinal,
            },
        ))
    }

    /// Writes a staged hit with neither the Channel nor its players held. The answer says whether
    /// the transaction committed; the caller gives it to [`Self::settle_pvp_swing`] under the guards.
    pub(super) fn commit_pvp_swing(
        &self,
        window: &mut SpellCommitWindow<'_, PendingPvpHit>,
        room: &QualifiedNativeEntryRoom,
        prepared: &PreparedPvpTarget,
        write: PvpSwingWrite<'_>,
    ) -> impl std::future::Future<Output = Result<bool, DurabilityError>> {
        Box::pin(async move {
            #[cfg(test)]
            faults::equipment_read(faults::EquipmentCheckpoint::Commit).await;
            // A busy holder keeps the target held, so its next due swing can ask again.
            #[cfg(test)]
            if faults::take(faults::Point::SwingHolderBusy) {
                return Err(DurabilityError::RootNotReady);
            }
            let pass = (match self
                .root
                .checkout_players_pass(&prepared.actors.characters())
                .await
                .checkout_outcome()
            {
                crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
                crate::durability::CheckoutOutcome::Busy(busy) => {
                    crate::gameplay_transport::flag_busy(busy);
                    Err(crate::durability::DurabilityError::RootNotReady)
                }
                crate::durability::CheckoutOutcome::Failed(error) => Err(error),
            })?;
            let mut context = (self, window, room, prepared, write);
            pass.run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, window, room, prepared, write) = ctx;
                    let mut tx = owner
                        .root
                        .with_periodic_lock_budget(item_tx::begin_field_owner_transaction(
                            holder, deadline,
                        ))
                        .await?;
                    let hit = window.attempt();
                    let (digest, ordinal) = (hit.digest, hit.ordinal);
                    let authority = match item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        window.permit(),
                        owner.root,
                        owner.character,
                        owner.holder,
                        &write.target.fence,
                        hit.batch.command,
                        digest,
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
                        hit.target_character,
                    )
                    .await?;
                    let facts = match prepared
                        .legal_in_transaction(&mut tx, owner.root, &authority, room, write.modes)
                        .await
                    {
                        Ok(facts) => facts,
                        Err(PvpRefusal::Illegal) => return Ok(false),
                        Err(PvpRefusal::Unavailable(error)) => return Err(error),
                    };
                    if facts.target_black != write.target.black {
                        return Err(DurabilityError::RootNotReady);
                    }
                    let source = hit.batch.caster;
                    let source_session = hit.batch.command.game_session_id();
                    let (target, target_session) = write.player;
                    if !owner
                        .states
                        .player_trades
                        .allows_combat_write(source_session, [])
                        || !owner
                            .states
                            .player_trades
                            .allows_combat_write(target_session, write.spends.iter().copied())
                    {
                        return Ok(false);
                    }
                    let equipment = write.target.equipment;
                    let equipment_authority = if write.spends.is_empty() {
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
                    if !facts.matches_equipment_fence(&equipment.fence) {
                        return Err(DurabilityError::RootNotReady);
                    }
                    character_equipment::check_combat_equipment_revisions(
                        &mut tx,
                        &equipment.equipment,
                    )
                    .await?;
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
                                &write.spends,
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
                    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
                    let damage = hit
                        .player
                        .health_receipt(target, write.effect_ordinal)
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
                    storage::commit_live_pvp_transaction(tx.into_inner(), deadline, window).await?;
                    Ok(true)
                })
            })
            .await
        })
    }

    /// Installs a committed hit, or releases the reservation of one that never committed. Any
    /// other outcome parks the hit in the lane until its receipt is read.
    pub(super) fn settle_pvp_swing(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        window: SpellCommitWindow<'_, PendingPvpHit>,
        result: Result<bool, DurabilityError>,
    ) -> Result<bool, DurabilityError> {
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
        let Ok(checked) = check_committed_owner_batch(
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

    /// The copies a hit makes stale: it writes both PvP rows and may spend or expire the
    /// target's worn charges. Held from the staging until the hit is settled.
    pub(super) fn pvp_swing_copies(&self, hit: &PendingPvpHit) -> HitCopies<'_> {
        let copies = &self.states.owner_copies;
        let target = crate::domain::CharacterId::from_bytes(hit.target_character).ok();
        let copies = HitCopies {
            _written: [
                copies.writing(
                    Whose::Session(hit.batch.command.game_session_id()),
                    Part::Pvp,
                ),
                copies.writing(Whose::Character(hit.target_character), Part::All),
            ],
            carried: self
                .states
                .journal
                .get()
                .zip(target)
                .map(|(journal, target)| (&**journal, target)),
        };
        copies.forget_carried();
        copies
    }

    /// Drops the copies of both sides of a harm that the caller's open transaction records. A
    /// later read waits for that transaction: every read of these rows uses its connection.
    pub(super) fn drop_harmed_copies(&self, sessions: [GameSessionId; 2]) {
        for session in sessions {
            self.states
                .owner_copies
                .drop_part(Whose::Session(session), Part::All);
            self.worn_item_used_up(session);
        }
    }

    pub(super) async fn resolve_pvp_hit(&self, permit: &mut SpellLanePermit, hit: PendingPvpHit) {
        let mut window = permit.open_commit_window(hit, park);
        window.mark_already_committed();
        let command = window.attempt().batch.command;
        let Ok(Some(fence)) = self.current_quest_fence(command.game_session_id()).await else {
            return;
        };
        let players = [
            *fence.character_id.as_bytes(),
            window.attempt().target_character,
        ];
        let Some(pass) = (match self
            .root
            .checkout_players_pass(&players)
            .await
            .checkout_outcome()
        {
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
        // The receipt is immutable and the reservation keeps both players, so the read needs
        // only the lane.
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
                        hit.digest,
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
        // The write whose outcome was unknown may have landed after the first drop.
        let copies = &self.states.owner_copies;
        copies.drop_part(Whose::Session(command.game_session_id()), Part::Pvp);
        copies.drop_part(
            Whose::Character(window.attempt().target_character),
            Part::All,
        );
        #[cfg(test)]
        faults::take(faults::Point::RecoveryRuntimeWait);
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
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
        let health_loss = hit.target_health_loss();
        let (target, ordinal, magnitude) = (effect.target, hit.ordinal, *magnitude);
        match result {
            Ok(true) => {
                let Ok(checked) = check_committed_owner_batch(
                    &runtime,
                    &states,
                    &hit.physical,
                    Some(&hit.player),
                ) else {
                    return;
                };
                let hit = window.install();
                if self.install_pvp_hit(&mut runtime, &mut states, hit, checked) {
                    attack.reconcile_pvp_impact(
                        command,
                        ordinal,
                        target,
                        Some((magnitude, health_loss, block)),
                    );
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
            self.worn_item_used_up(session);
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
    // legal_player refuses same-party harm before any of these writers.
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

/// One harmed player of a cast, decided under the Channel guards. [`write_spell_harm`] writes it.
pub(super) struct SpellHarm {
    facts: storage::LivePvpFacts,
    ordinal: u16,
    binding: [u8; 32],
    damage: u32,
    paralysis: bool,
    target: ExactActorRef,
    target_session: GameSessionId,
    /// RUSE dodged the hit, so the target's gear spends no charge.
    dodged: bool,
}

/// Decides the harm of a native spell under the Channel guards and stages its combat locks.
#[allow(clippy::too_many_arguments)]
pub(super) async fn plan_spell_harm(
    reads: &mut CastReads<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    batch: &OwnerCombatBatch,
    player: &mut PlayerBatchPreflight,
    pvp: SpellPvp<'_>,
    field_cast: bool,
) -> Result<Vec<SpellHarm>, SpellCastDisposition> {
    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
    let mut pvp_locks = Vec::new();
    let mut harm = Vec::new();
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
        let Some(tx) = reads.stored() else {
            return Err(SpellCastDisposition::Rejected);
        };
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
            pvp,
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
        let dodged = !paralysis
            && crate::spell::actor_conditions::ruse_dodges(
                runtime,
                effect.target,
                target_state,
                batch.occurrence.id.as_bytes(),
                u64::from(effect.sub_ordinal),
            );
        pvp_locks.extend(harm_locks(
            &facts,
            (batch.caster, batch.command.game_session_id()),
            (effect.target, *target_session),
        ));
        harm.push(SpellHarm {
            facts,
            ordinal: effect.sub_ordinal,
            binding,
            damage,
            paralysis,
            target: effect.target,
            target_session: *target_session,
            dodged,
        });
    }
    player.pvp_locks = pvp_locks;
    Ok(harm)
}

/// Native spells write harm in their existing cost/training SQL transaction, after the owner
/// released its Channel guards. A target whose gear changed since the cast was prepared refuses
/// the cast, as it did under the guards. A failed statement is `Unavailable`, never a refusal:
/// PostgreSQL accepts nothing more on that transaction.
///
/// All PvP writers of one World take their locks in this order: the admission relations, the
/// writer's own Character root (melee then the two Guilds), the World party lock, the targets'
/// equipment and worn items, the PvP state rows in ascending Character id, the damage ledger,
/// the aggression row and the harm row. Melee and shots (`commit_pvp_swing`), death
/// (`pvp_death_consequences`), the logout deadlines and the skull expiry (`pvp_state`) follow it
/// for one victim or for one sorted list. A cast has several victims, so it finishes each step
/// for all of them before the next one.
///
/// Two locks stand outside that order: a geared target's Character root, which the equipment read
/// takes after the caster's own, and the roots and rows of a field cycle with several sources
/// (`player_field`), which follow the ticks. Two ways keep them from a deadlock. Melee and shots
/// name both players as the owners of their pass, which locks them in one order before the first
/// row (`DurabilityRoot::checkout_players_pass`). A cast and a field cycle learn their victims
/// and sources only inside the transaction, so they, death and the deadlines still lock the
/// admission relations `EXCLUSIVE` and never run beside another writer.
pub(super) async fn write_spell_harm(
    tx: &mut Transaction<'_, Postgres>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &item_tx::SpellItemAuthority,
    command: CommandRef,
    harm: &[SpellHarm],
    protection: &SpellProtection,
) -> Result<Vec<SpellChargeWrite>, PvpRefusal> {
    if harm.is_empty() {
        return Ok(Vec::new());
    }
    let digest = authority.compatible_content_digest();
    let mut charge_writes: Vec<SpellChargeWrite> = Vec::new();
    let mut geared: Vec<&SpellHarm> = harm.iter().filter(|hit| !hit.paralysis).collect();
    // Stable, so the hits on one target keep their order and the first names its charge spend.
    geared.sort_by_key(|hit| hit.facts.target());
    for hit in geared {
        if let Some(expected) = protection
            .equipment
            .iter()
            .find(|gear| gear.actor == hit.target)
        {
            let (equipment_authority, current, charges) = owner
                .read_charge_protection(tx, hit.target_session, digest)
                .await?;
            if current != expected.snapshot {
                return Err(PvpRefusal::Illegal);
            }
            if let Some((_, items)) = protection
                .spends
                .iter()
                .find(|(ordinal, _)| *ordinal == hit.ordinal)
                && !hit.dodged
            {
                if let Some(write) = charge_writes
                    .iter_mut()
                    .find(|write| write.session == hit.target_session)
                {
                    write.items.extend(items);
                } else {
                    charge_writes.push(SpellChargeWrite {
                        authority: equipment_authority,
                        charges,
                        items: items.clone(),
                        hit: (command, hit.ordinal, hit.binding),
                        session: hit.target_session,
                    });
                }
            }
        } else if !storage::unarmoured_pvp_target_in_transaction(tx, &hit.facts).await? {
            return Err(PvpRefusal::Illegal);
        }
    }
    let facts: Vec<_> = harm.iter().map(|hit| &hit.facts).collect();
    let rows = storage::lock_spell_harm_rows_in_transaction(tx, authority, &facts).await?;
    for hit in harm {
        owner.drop_harmed_copies([command.game_session_id(), hit.target_session]);
        storage::record_spell_harm_in_transaction(
            tx,
            authority,
            &rows,
            &hit.facts,
            hit.ordinal,
            hit.binding,
            hit.damage,
        )
        .await?;
    }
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
        SelectionRead,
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod summon_hit_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionDefinition, ConditionValues, DotElement};

    /// Only damage over time is renamed for the owner of its ticks; agony, which that owner
    /// does not deal, is left out before it reaches a player.
    #[test]
    fn a_player_gets_the_poison_and_the_slowness_of_a_summon_but_no_agony() {
        let made =
            |values| summon_hit_condition(&ConditionDefinition::new("test:bite", 3, values)?);
        let values = ConditionValues::DamageOverTime {
            element: DotElement::Poison,
            total_min: 10,
            total_max: 10,
            per_tick: 1,
            interval_ms: 2_000,
            delayed: true,
        };
        let poison = made(values).unwrap();
        assert_eq!(
            (poison.key(), poison.revision(), poison.values()),
            (SUMMON_HIT_CONDITION, 3, values)
        );
        let slow = made(ConditionValues::Speed {
            paralysis: true,
            range: oteryn_gameplay_domain::domain::condition::SpeedRange {
                a_min: 0,
                b_min: -40,
                a_max: 0,
                b_max: -40,
            },
            duration_ms: 5_000,
        });
        assert_eq!(slow.unwrap().key(), "test:bite");
        let agony = ConditionValues::Agony {
            total_min: 10,
            total_max: 10,
            per_tick: 1,
            interval_ms: 2_000,
            delayed: true,
        };
        assert!(made(agony).is_none());
    }
}

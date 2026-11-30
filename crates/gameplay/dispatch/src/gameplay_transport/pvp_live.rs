//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use super::{
    ComposedFreshAdmission,
    actor_spell::{
        ChannelSpellStates, PlayerBatchPreflight, check_owner_batch, install_owner_batch,
    },
    attack::{
        ChannelAttackStates, CombatPosition, combat_position, player_block::PreparedPlayerBlock,
        skill_training::TrainingDue,
    },
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment::{self, EquipmentAuthority, EquipmentSnapshot};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{
    DurabilityError, SqlxFailureClass, pvp_live as storage, spell_item_transaction as item_tx,
};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, StagedSpellBatch,
};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::pvp::{PvpActor, PvpTarget, check_pvp_legality};
use oteryn_gameplay_durability::durability::native_world_read::{self, PreparedCombatTileRead};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;
use std::future::Future;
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
    )
    .map_err(|_| reject())?;
    if matches!(damage, PvpDamage::Spell)
        && !storage::unarmoured_pvp_target_in_transaction(tx, &facts).await?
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

    pub(super) fn allows_combat(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        trades: &super::player_trade::TradeBook,
        now: SemanticTimeMicros,
    ) -> bool {
        !states.player_hidden_from(runtime, self.source.0, self.target.0, now)
            && trades.allows_combat_write(self.source.1, [])
            && trades.allows_combat_write(self.target.1, [])
    }

    pub(super) fn target(&self) -> ExactActorRef {
        self.target.0
    }

    async fn read_legality(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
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
        let facts = match storage::read_prepared_live_pvp_in_transaction(
            tx,
            owner.root,
            authority,
            &self.actors,
        )
        .await
        {
            Ok(facts) => facts,
            Err(item_tx::SpellItemError::Rejected(_)) => return Ok(None),
            Err(error) => return Err(swing_read_error(error)),
        };
        let protection = if storage::unarmoured_pvp_target_in_transaction(tx, &facts)
            .await
            .map_err(swing_read_error)?
        {
            None
        } else {
            match owner
                .read_charge_protection(tx, self.target.1, room.compiled().server_digest())
                .await
            {
                Ok(protection) => Some(protection),
                Err(PvpRefusal::Illegal) => return Ok(None),
                Err(PvpRefusal::Unavailable(error)) => return Err(error),
            }
        };
        Ok(Some(SwingPvpLegality {
            facts,
            protection,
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

pub(super) fn retryable_swing_contention(error: &DurabilityError) -> bool {
    matches!(
        error,
        DurabilityError::RootUnavailable
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
    )
}

pub(super) struct SwingPvpLegality {
    facts: storage::LivePvpFacts,
    protection: Option<(EquipmentAuthority, EquipmentSnapshot, CombatCharges)>,
    source: (u32, bool, Option<bool>),
    target: (u32, bool, Option<bool>),
}

impl SwingPvpLegality {
    pub(super) fn equipment(&self) -> Option<Arc<EquipmentSnapshot>> {
        self.protection
            .as_ref()
            .map(|(_, snapshot, _)| Arc::new(snapshot.clone()))
    }

    pub(super) async fn refresh_relations(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        target: &PreparedSwingTarget,
    ) -> Result<(), DurabilityError> {
        self.facts
            .refresh_swing_relations(tx, &target.actors)
            .await
            .map_err(swing_read_error)
    }

    pub(super) fn allowed(
        &mut self,
        runtime: &ChannelRuntimeV1,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<bool, DurabilityError> {
        let (source, target) = (self.source, self.target);
        self.facts
            .prove_for_swing(runtime, |facts| {
                check_player_legality(facts, modes, source, target, false).is_ok()
            })
            .ok_or(DurabilityError::RootUnavailable)
    }

    pub(super) fn black(
        &mut self,
        runtime: &ChannelRuntimeV1,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> Result<Option<bool>, DurabilityError> {
        let (source, target) = (self.source, self.target);
        self.facts
            .prove_for_swing(runtime, |facts| {
                check_player_legality(facts, modes, source, target, false)
                    .ok()
                    .map(|()| facts.target_black)
            })
            .ok_or(DurabilityError::RootUnavailable)
    }
}

enum SwingWrite {
    Committed,
    Rejected,
    Retry,
}

#[derive(Debug, Clone)]
pub(super) struct PvpSwingTarget {
    pub(super) black: bool,
    pub(super) equipment: Option<Arc<EquipmentSnapshot>>,
}

pub(super) struct PvpSwingProtection {
    pub(super) target: PvpSwingTarget,
    pub(super) spends: BTreeSet<[u8; 16]>,
    pub(super) block: Option<PreparedPlayerBlock>,
}

/// Exact staged swing retained across a cancelled or unknown SQL COMMIT.
#[derive(Debug)]
pub struct PendingPvpHit {
    batch: OwnerCombatBatch,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
    target_character: [u8; 16],
    expired_equipment_of: Option<GameSessionId>,
    block: Option<PreparedPlayerBlock>,
    ordinal: u16,
    binding: [u8; 32],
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
    pub(super) async fn with_swing_proof<C: Send, T: Send>(
        &self,
        context: &mut C,
        prove: impl for<'a, 'tx> FnOnce(
            &'a mut C,
            &'a mut Transaction<'tx, Postgres>,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<T, DurabilityError>> + Send + 'a>,
        > + Send
        + 'static,
    ) -> Result<T, DurabilityError> {
        let mut published = None;
        let result = self
            .root
            .try_issue_semantic_pass()?
            .run_with_context(
                &mut (context, &mut published),
                move |holder, deadline, (context, published)| {
                    Box::pin(async move {
                        let mut tx =
                            item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                        **published = Some(prove(context, &mut tx).await?);
                        tx.rollback().await?;
                        Ok(())
                    })
                },
            )
            .await;
        // The read-only transaction fenced a runtime decision that may already be visible.
        // Cleanup errors must not turn published selection or mana payment into a retry.
        match published {
            Some(value) => Ok(value),
            None => result.and(Err(DurabilityError::InvalidStoredState)),
        }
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
                .map_err(swing_read_error)?;
                let result = prepared
                    .read_legality(&mut tx, owner, &authority, room)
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
        extension: bool,
        cleave: bool,
        protection: PvpSwingProtection,
        damage: crate::spell::cast::PreparedWheelAttackHit,
        condition: Option<(
            crate::foundation::ConditionDefinition,
            oteryn_simulation_determinism::DecisionOccurrenceId,
        )>,
        leech: Option<&super::item_spell_augments::leech_projection::Target>,
        trained: &mut TrainingDue,
    ) -> Result<bool, DurabilityError> {
        let Some(effect) = batch.effects.first() else {
            return Ok(false);
        };
        let target = effect.target;
        let source = batch.caster;
        let command = batch.command;
        let source_session = command.game_session_id();
        let runtime_allows =
            move |owner: &Self,
                  (prepared, room): (&PreparedSwingTarget, &QualifiedNativeEntryRoom),
                  runtime: &ChannelRuntimeV1,
                  states: &ChannelSpellStates,
                  objects: &LocalObjectRuntime,
                  attack: &super::attack::ChannelAttackStates| {
                !(cleave && attack.expert_modes(source, source_session).modes.secure)
                    && prepared.current_for(runtime, states, room, objects)
                    && prepared.allows_combat(
                        runtime,
                        states,
                        &owner.states.player_trades,
                        owner.owner_now(),
                    )
                    && attack.holds_swing(
                        (runtime, states),
                        source,
                        source_session,
                        primary,
                        command,
                        extension,
                    )
            };
        // A busy holder happens before there is a physical reservation or an unresolved write.
        // Leave the queued impact available to retry with its original ordinal.
        #[cfg(test)]
        if faults::take(faults::Point::SwingHolderBusy) {
            return Err(DurabilityError::RootUnavailable);
        }
        let Some(fence) = self.current_quest_fence_durable(source_session).await? else {
            return Ok(false);
        };
        let pass = self.root.try_issue_semantic_pass()?;
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        {
            let objects = self.door.lock().await;
            let attack = self.states.attack.lock().await;
            if !runtime_allows(
                self,
                (&prepared, room),
                &runtime,
                &states,
                &objects,
                &attack,
            ) {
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
        for item in &protection.spends {
            binding.update(item);
        }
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
            block: protection.block,
            ordinal,
            binding,
        };
        let digest = runtime.content_pin().server_artifact_digest();
        drop(states);
        drop(runtime);
        let mut window = permit.open_commit_window(hit, park);
        // Dropping the window parks the physical reservation even if cancelled before COMMIT.
        let mut context = (self, room, &prepared, &mut window);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, room, prepared, window) = ctx;
                    let mut tx = item_tx::begin_field_owner_transaction(holder, deadline).await?;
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
                    .map_err(swing_read_error)?;
                    #[cfg(test)]
                    super::attack::io_test::pause(super::attack::io_test::Phase::Pvp).await;
                    prepared.actors.lock_guild_membership(&mut tx).await?;
                    let Some(mut legality) = prepared
                        .read_legality(&mut tx, owner, &authority, room)
                        .await?
                    else {
                        tx.into_inner().rollback().await?;
                        return Ok(SwingWrite::Rejected);
                    };
                    let target_session = prepared.target.1;
                    if legality
                        .protection
                        .as_ref()
                        .map(|(_, equipment, _)| equipment)
                        != protection.target.equipment.as_deref()
                    {
                        tx.into_inner().rollback().await?;
                        return Ok(SwingWrite::Retry);
                    }
                    if let Some((equipment_authority, _, charges)) = &legality.protection {
                        let expired = charges
                            .spend(
                                &mut tx,
                                equipment_authority,
                                (hit.batch.command, ordinal, hit.binding),
                                digest,
                                &protection.spends,
                            )
                            .await?;
                        if expired {
                            window.attempt_mut().expired_equipment_of = Some(target_session);
                        }
                    }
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
                    if let Err(refusal) = storage::record_live_pvp_harm_in_transaction(
                        &mut tx,
                        &authority,
                        &legality.facts,
                        ordinal,
                        hit.binding,
                        damage,
                    )
                    .await
                    .map_err(PvpRefusal::from)
                    {
                        // A definite refusal rolls back the hit and lets the queue drop it.
                        return match refusal {
                            PvpRefusal::Illegal => {
                                tx.into_inner().rollback().await?;
                                Ok(SwingWrite::Rejected)
                            }
                            PvpRefusal::Unavailable(error) => Err(error),
                        };
                    }
                    #[cfg(test)]
                    super::attack::io_test::pause(super::attack::io_test::Phase::PvpFinal).await;
                    // Never wait on a Channel lock with a SQL transaction open.
                    let marked = legality.facts.marked;
                    let relation = legality.facts.relation;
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
                        let attack = owner
                            .states
                            .attack
                            .try_lock()
                            .map_err(|_| DurabilityError::RootUnavailable)?;
                        let modes = attack.expert_modes(source, source_session);
                        if !runtime_allows(
                            owner,
                            (prepared, room),
                            &runtime,
                            &states,
                            &objects,
                            &attack,
                        ) || !owner
                            .states
                            .player_trades
                            .allows_combat_write(target_session, protection.spends.iter().copied())
                        {
                            return Ok(false);
                        }
                        let (source, target) = (legality.source, legality.target);
                        let (black, final_marked, final_relation) = legality
                            .facts
                            .prove_for_swing(&runtime, |facts| {
                                (
                                    check_player_legality(facts, modes, source, target, false)
                                        .ok()
                                        .map(|()| facts.target_black),
                                    facts.marked,
                                    facts.relation,
                                )
                            })
                            .ok_or(DurabilityError::RootUnavailable)?;
                        let Some(black) = black else {
                            return Ok(false);
                        };
                        if black != protection.target.black
                            || final_marked != marked
                            || final_relation != relation
                        {
                            return Err(DurabilityError::RootUnavailable);
                        }
                        let hit = window.attempt_mut();
                        if hit
                            .block
                            .as_ref()
                            .is_some_and(|block| !block.current_for(&attack))
                        {
                            return Err(DurabilityError::RootUnavailable);
                        }
                        check_pending_swing(hit, &runtime, &states)?;
                        hit.player.seal_pvp_swing_environment();
                        // The staged hit is authorized here. Later controls apply to subsequent
                        // impacts while the exact physical reservation protects this SQL commit.
                        Ok(true)
                    };
                    match validate() {
                        Ok(true) => {}
                        Ok(false) => {
                            tx.into_inner().rollback().await?;
                            return Ok(SwingWrite::Rejected);
                        }
                        Err(DurabilityError::RootUnavailable) => {
                            tx.into_inner().rollback().await?;
                            return Ok(SwingWrite::Retry);
                        }
                        Err(error) => return Err(error),
                    };
                    #[cfg(test)]
                    if faults::take(faults::Point::BeforeCommit) {
                        return Err(DurabilityError::Unavailable);
                    }
                    #[cfg(test)]
                    super::attack::io_test::pause(super::attack::io_test::Phase::PvpCommit).await;
                    storage::commit_live_pvp_transaction(tx.into_inner(), deadline, window).await?;
                    Ok(SwingWrite::Committed)
                })
            })
            .await;
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) if !window.commit_called() && retryable_swing_contention(&error) => {
                SwingWrite::Retry
            }
            // The queued impact waits for reconciliation of any parked reservation.
            Err(error) => return Err(error),
        };
        if !matches!(outcome, SwingWrite::Committed) {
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
        #[cfg(test)]
        if faults::take(faults::Point::AfterCommit) {
            return Err(DurabilityError::CommitOutcomeUnknown);
        }
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Ok(checked) = check_pending_swing(window.attempt_mut(), &runtime, &states) else {
            return Ok(false);
        };
        let mut attack = self.states.attack.lock().await;
        let hit = window.install();
        Ok(self.install_pvp_hit(
            &mut runtime,
            &mut states,
            &mut attack,
            hit,
            checked,
            trained,
        ))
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
        let hit = window.attempt();
        let Some(effect) = hit.batch.effects.first() else {
            return;
        };
        let crate::spell::combat_batch::OwnerCombatChange::Damage { magnitude, .. } =
            &effect.change
        else {
            return;
        };
        let (target, ordinal, magnitude) = (effect.target, hit.ordinal, *magnitude);
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let mut attack = self.states.attack.lock().await;
        let mut trained = TrainingDue::new();
        match result {
            Ok(true) => {
                let Ok(checked) = check_pending_swing(window.attempt_mut(), &runtime, &states)
                else {
                    return;
                };
                let hit = window.install();
                if self.install_pvp_hit(
                    &mut runtime,
                    &mut states,
                    &mut attack,
                    hit,
                    checked,
                    &mut trained,
                ) {
                    attack.reconcile_pvp_impact(command, ordinal, target, Some(magnitude));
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
        drop(attack);
        drop(states);
        drop(runtime);
        self.save_trained_levels(trained).await;
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    fn install_pvp_hit(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        hit: PendingPvpHit,
        checked: super::actor_spell::CheckedOwnerBatch,
        trained: &mut TrainingDue,
    ) -> bool {
        let applied =
            install_owner_batch(runtime, states, hit.physical, Some(hit.player), checked).applied;
        if applied {
            if let Some(block) = hit.block {
                let formula = self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .and_then(|content| content.training_formula());
                block.install(runtime, states, attack, formula, trained);
            }
            if let Some(session) = hit.expired_equipment_of {
                self.states.tutorial_sessions.inventory_changed(session);
            }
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

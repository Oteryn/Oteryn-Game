//! The actual Channel cast joins source facts, locked Item reads, player payment,
//! physical HP and the existing owner timer lane. No input here is wire authority.
//! Lock order (SPELL-LOCK-2 §1.2): Spell Owner Lane -> runtime -> player states ->
//! LocalObject door -> attack. The Channel guards are held through preparation, the
//! staged installation and the new-write verdict (S), then released; the `COMMIT`, the
//! post-commit transaction and every write after S run with only the lane held.
//! S answers from reads made before it. A read it misses is noted, the guards are released,
//! the read is made and S starts again, at most [`SPAN_REREADS`] times.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::may_heal_player;
pub mod cast_reads;
pub mod delayed_strikes;
pub mod empowerment;
pub mod from_memory;
pub mod monk_equipment;
pub mod native_animate_read;
pub mod native_companion_item_cast;
pub mod native_world_item_cast;
pub mod ordinary_combat;
pub mod ordinary_field_items;
pub mod outgoing_charms;
pub mod preparation;
pub mod rune_item_cast;

use crate::ability::AbilityOccurrence;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::durability::admission_journal::party_target_binding::{
    CurrentPartyPresence, CurrentVisibleActorObservation,
};
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::spell_item_transaction::{SpellItemAuthority, SpellItemError};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, CommandRef, ExactActorRef, GameSessionId, MovementFacing,
    MovementLocalPosition,
};
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::TilePosition;
use crate::spell::combat_batch::{CombatBatchReceipt, Error, LiveActorBinding, OwnerCombatBatch};
use crate::spell::delayed_execution::{
    CastBinding, SavedNativeOwnerEffect, ScheduleRequest, SpellTimerOccurrence, TimerPayload,
    ValidatedTimerInstall,
};
use crate::spell::native_combat::{Direction, NativeCombatPlan};
use crate::spell::owned_cast_facts::{OwnedCastFacts, OwnedFactsError};
use crate::spell::{Execution, OperationalCastFacts, SpellBook, SpellDefinition};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::{
    NativeMarkerIntent, PendingNativeCast, PreparedNativeCombatCast, tile,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::commit_owner_batch;
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_durability::durability::native_world_read::{
    CombatTileFacts, PreparedProjectileMap,
};
use oteryn_gameplay_entities::runtime_actor_carrier::PositionedActorsNear;
use oteryn_gameplay_spell_rules::dispatch_plans::geometry as cast_plans;
pub(crate) use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::is_source_self;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::{
    ParameterSpellCastIntent, ParameterSpellCastResult, decode_parameter_spell_cast_result,
    encode_parameter_spell_cast_intent,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;

pub fn direct_companion_spell(spell: &SpellDefinition) -> bool {
    native_companion_item_cast::direct_applicable(spell)
}

pub type AnimateCastGuards<'a> = (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
    tokio::sync::MutexGuard<'a, LocalObjectRuntime>,
);

pub fn plan_position(p: TilePosition) -> cast_plans::TilePosition {
    (p.x, p.y, p.floor)
}

pub fn cast_position(p: cast_plans::TilePosition) -> TilePosition {
    TilePosition {
        x: p.0,
        y: p.1,
        floor: p.2,
    }
}

pub fn cast_direction(d: cast_plans::Direction) -> Direction {
    match d {
        (0, -1) => Direction::North,
        (1, -1) => Direction::NorthEast,
        (1, 0) => Direction::East,
        (1, 1) => Direction::SouthEast,
        (0, 1) => Direction::South,
        (-1, 1) => Direction::SouthWest,
        (-1, 0) => Direction::West,
        _ => Direction::NorthWest,
    }
}

pub fn wheel_stage_without_owner(
    wheel: &Value,
    error: OwnedFactsError,
    has_current_wheel: bool,
) -> Result<u8, SpellCastDisposition> {
    oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::wheel_stage_without_owner(
        wheel,
        error == OwnedFactsError::UnavailableWheel,
        has_current_wheel,
    )
    .map_err(|_| SpellCastDisposition::Rejected)
}

/// Candidate work budget: exceeding it refuses the whole cast, never clips its area/chain.
pub const MAX_WORLD_TILES: usize = 4096;

pub const MAX_SIGHT_DISTANCE: u32 = 64;

/// How far around the caster a cast looks for actors. Its targets stand within
/// [`MAX_SIGHT_DISTANCE`], a chain or a Carnage kill reaches a few tiles past the last of them,
/// and nothing farther has a say in the cast.
pub const CAST_ROSTER_REACH: u16 = 96;

/// The players and creatures a cast of `caster` can have to do with.
pub fn cast_roster(
    runtime: &ChannelRuntimeV1,
    caster: ExactActorRef,
) -> Result<PositionedActorsNear, SpellCastDisposition> {
    let at = runtime
        .read_actor_position(caster)
        .map_err(|_| SpellCastDisposition::Rejected)?
        .position();
    cast_roster_at(runtime, at)
}

pub fn cast_roster_at(
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> Result<PositionedActorsNear, SpellCastDisposition> {
    runtime
        .positioned_actors_near(at, CAST_ROSTER_REACH)
        .map_err(|_| SpellCastDisposition::Rejected)
}

/// The creatures of `roster` on the caster's floor. A cast hits nobody on another floor.
pub fn roster_creatures(
    runtime: &ChannelRuntimeV1,
    roster: &PositionedActorsNear,
) -> Result<Vec<crate::foundation::CompanionSnapshot>, SpellCastDisposition> {
    let floor = roster.centre().floor;
    roster
        .iter()
        .filter(|(_, at, session)| session.is_none() && at.position().floor == floor)
        .map(|(actor, _, _)| {
            runtime
                .companion_snapshot(*actor)
                .map_err(|_| SpellCastDisposition::Rejected)
        })
        .collect()
}

/// The states a cast rests on: those of the players in `roster`, who are all it can hit, and of
/// the players whose creatures stand in it. The other players of the Channel are not copied.
pub fn roster_players(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    roster: &PositionedActorsNear,
    creatures: &[crate::foundation::CompanionSnapshot],
) -> Vec<(ExactActorRef, GameSessionId, PlayerSpellState)> {
    let masters = creatures
        .iter()
        .filter_map(|creature| creature.state.master.map(|master| master.actor));
    let named = roster
        .iter()
        .filter(|(_, _, session)| session.is_some())
        .map(|(actor, _, _)| *actor)
        .chain(masters)
        .chain(std::iter::once(caster))
        .map(|actor| actor.actor_local_id())
        .collect::<BTreeSet<_>>();
    states
        .actors
        .iter()
        .filter(|(actor, session, _)| {
            named.contains(&actor.actor_local_id())
                && states.get(runtime, *actor, *session).is_some()
        })
        .cloned()
        .collect()
}

/// The guarded S verdict refused a new write; only this error proves the refusal.
pub const NATIVE_NEW_WRITE_REFUSED: &str = "native new-write source eligibility changed";

#[derive(Debug)]
pub enum NativeCastDispatch {
    NotApplicable,
    Outcome(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome),
    /// A legacy USE refusal retains its registered result encoding.
    RuneRefused(oteryn_protocol_oteryn::world_object::UseDisposition),
    /// The FND owner must keep the original command outstanding, without terminal rejection.
    Pending,
}

/// The complete attempt of a committing writer, parked in the spell lane's `unresolved` record
/// (ARCH-SPELL-LOCK-2 §1.6) when its `COMMIT` succeeded, or may have, without an install. Each
/// variant holds its install fields by value.
#[derive(Debug)]
pub enum UnresolvedSpellCommit {
    ElementalArrival(Box<oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::elemental_arrival::PendingElementalArrival>),
    Enchanting(Box<oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::enchanting::PendingEnchanting>),
    PlayerField(Box<crate::gameplay_transport::actor_spell::player_field::PendingPlayerField>),
    FieldRemoval(Box<crate::gameplay_transport::field_removal::PendingFieldRemoval>),
    Ranged(Box<crate::gameplay_transport::attack::ranged::PendingShot>),
    ConditionPotion(Box<oteryn_gameplay_dispatch_core::gameplay_transport::item_use::condition_potions::PendingConditionPotion>),
    /// The item gate and ingress ledger retain the exact USE for reconnect recovery.
    KooldownAidReadCancelled,
    Pvp(Box<crate::gameplay_transport::pvp_live::PendingPvpHit>),
    Native(Box<PendingNativeCast>),
    WorldItem(Box<oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast>),
    Parameter(Box<oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::parameter_cast::PreparedParameterCast>),
    Familiar(Box<oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::PreparedFamiliarCast>),
    /// A resolution was dropped while the attempt sat in its caster's pending marker.
    InMarker(ParkedMarker),
}

/// The pending-marker list that holds an attempt during its resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParkedMarkerKind {
    Native,
    WorldItem,
    Parameter,
    Familiar,
}

/// The caster's pending marker that holds a resolving attempt (§1.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParkedMarker {
    pub kind: ParkedMarkerKind,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
}

/// Keeps the lane fenced across the awaits of a resolution (§1.6). From the move of the parked
/// attempt into its caster's marker until the resolver installs, releases or parks it, dropping
/// the resolution (a cancelled task) parks a reference to that marker, so no other key-33 writer
/// takes the lane while the attempt may be committed and is not installed.
pub struct ResolutionFence {
    pub permit: Option<SpellLanePermit>,
    pub marker: Option<ParkedMarker>,
}

impl ResolutionFence {
    pub fn permit(&mut self) -> &mut SpellLanePermit {
        match self.permit.as_mut() {
            Some(permit) => permit,
            None => unreachable!("a resolution fence holds its permit until it finishes"),
        }
    }

    /// The resolver returned: its own exit already installed, released or parked the attempt.
    pub fn finish(mut self) -> SpellLanePermit {
        self.marker = None;
        match self.permit.take() {
            Some(permit) => permit,
            None => unreachable!("a resolution fence holds its permit until it finishes"),
        }
    }
}

impl Drop for ResolutionFence {
    fn drop(&mut self) {
        if let (Some(permit), Some(marker)) = (self.permit.as_mut(), self.marker.take())
            && !permit.has_unresolved()
        {
            permit
                .open_commit_window(marker, UnresolvedSpellCommit::park_marker)
                .park();
        }
    }
}

impl UnresolvedSpellCommit {
    pub fn park_marker(marker: ParkedMarker) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::InMarker(marker))
    }
    /// The reference a cancelled writer pass parks for its caster's marker (§1.6).
    pub fn park_vacant(
        kind: ParkedMarkerKind,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Box<dyn std::any::Any + Send> {
        Self::park_marker(ParkedMarker {
            kind,
            actor,
            session,
        })
    }
    pub fn park_native(attempt: PendingNativeCast) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Native(Box::new(attempt)))
    }
    pub fn park_world_item(
        attempt: oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::WorldItem(Box::new(attempt)))
    }
    pub fn park_parameter(
        attempt: oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::parameter_cast::PreparedParameterCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Parameter(Box::new(attempt)))
    }
    pub fn park_familiar(
        attempt: oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::familiar_cast::PreparedFamiliarCast,
    ) -> Box<dyn std::any::Any + Send> {
        Box::new(Self::Familiar(Box::new(attempt)))
    }
}

/// Moves a parked native attempt into its caster's marker for the resolution (§1.6).
pub fn restore_parked_native(
    states: &mut ChannelSpellStates,
    attempt: PendingNativeCast,
) -> ParkedMarker {
    let (actor, session, command) = (
        attempt.actor,
        attempt.session,
        attempt.prepared.batch.command,
    );
    let intent: NativeMarkerIntent = (
        attempt.intent,
        attempt.rune,
        attempt.parameter.clone(),
        attempt.legacy.clone(),
    );
    oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::restore(
        &mut states.pending_native,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    ParkedMarker {
        kind: ParkedMarkerKind::Native,
        actor,
        session,
    }
}

/// A resolution that a retry cannot complete keeps the lane fenced until a Channel reload.
pub fn log_unresolved_spell_commit(
    emit: fn(&str, &oteryn_error_codes::Line<'_>),
    _permit: &SpellLanePermit,
    writer: &str,
    outcome: &str,
) {
    let detail = format!("writer={writer} outcome={outcome}");
    emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Error,
            "spell_lane",
            "unresolved_spell_commit_kept",
        )
        .detail(&detail),
    );
}

/// Who runs a cast pass. Only a fresh foreground cast may be refused before it starts; the
/// other callers resolve an original whose outcome is still owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastCaller {
    Foreground,
    /// An item use, which answers with the USE dispositions.
    Rune,
    Reconcile,
}

impl CastCaller {
    /// Keeps the command outstanding, which ends a foreground connection without a reply. The
    /// line names the exit for the operator.
    pub fn keep_pending(self, exit: &'static str, reason: &'static str) -> NativeCastDispatch {
        if self != Self::Reconcile {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=spell_cast_pending exit={exit} reason={reason}"
            ));
        }
        NativeCastDispatch::Pending
    }
}

/// The holder or its pass deadline ended the step, so no owner write can have started.
pub fn is_cast_contention(error: &CharacterAuthorityError) -> bool {
    matches!(error, CharacterAuthorityError::Unavailable(error)
        if error.is_holder_unavailable()
            || matches!(error, DurabilityError::RootPassDeadlineExceeded))
}

/// After the marker is settled: no commit of this caster is owed and the cast's own fence
/// still names the live owner.
pub fn still_owns_cast(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    attacker: CharacterId,
    fence: &crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> bool {
    !states.has_pending_spell_commit(actor, session)
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id() == attacker
                    && lease.generation() == fence.character_lease_generation
            })
}

pub fn authority_error_token(error: &CharacterAuthorityError) -> &'static str {
    match error {
        CharacterAuthorityError::Rejected => "rejected",
        CharacterAuthorityError::Conflict => "conflict",
        CharacterAuthorityError::NameUnavailable => "name_unavailable",
        CharacterAuthorityError::Unavailable(error) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::durability_error_token(error)
        }
    }
}

/// The outcome token a resolver logs when its attempt stays parked.
pub fn dispatch_outcome_token(dispatch: &NativeCastDispatch) -> &'static str {
    match dispatch {
        NativeCastDispatch::NotApplicable => "not_applicable",
        NativeCastDispatch::Pending => "pending",
        NativeCastDispatch::RuneRefused(_) => "refused",
        NativeCastDispatch::Outcome(outcome) => match outcome.disposition {
            SpellCastDisposition::Cast => "cast",
            _ => "refused",
        },
    }
}

pub fn reject<T>() -> Result<T, SpellCastDisposition> {
    Err(SpellCastDisposition::Rejected)
}

pub struct PaidOwnerSelf {
    pub next: PlayerSpellState,
    pub anchor: crate::foundation::runtime_actor_spell_types::SpellAnchor,
    pub ability_variant: Option<crate::spell::executable_catalog::DefinitionRef>,
    pub party_heal: Option<(ExactActorRef, i64)>,
    pub companion_updates: Vec<(
        crate::foundation::CompanionSnapshot,
        crate::foundation::CompanionState,
    )>,
    pub companions: Vec<crate::foundation::CompanionSnapshot>,
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_paid_self(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    owned: &OwnedCastFacts,
    content: &NativeGameplayState,
    before: &PlayerSpellState,
    spell: &SpellDefinition,
    book: &SpellBook,
    operational: &OperationalCastFacts,
    caster: &crate::spell::CasterState,
    party: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::party_spell_owner::SourcePartyWorld,
    >,
    actor_label: &str,
    command: CommandRef,
    occurrence: AbilityOccurrence,
    now: SemanticTimeMicros,
    draw: &mut dyn FnMut(i64, i64) -> i64,
) -> Result<PaidOwnerSelf, SpellCastDisposition> {
    let focus_parameters = match &spell.execution {
        Execution::ActorFocus { profile } => Some(profile.clone()),
        Execution::NativeProfile(p)
            if p.spell()["execution"]["native_behavior"]["key"] == "monk_focus" =>
        {
            Some(p.spell()["execution"]["native_behavior"]["parameters"].clone())
        }
        _ => None,
    };
    if let Some(parameters) = focus_parameters {
        let world = party.ok_or(SpellCastDisposition::Rejected)?;
        let paid = crate::spell::cast::prepare_focus_owner_cast_with_caster(
            before,
            spell,
            book,
            operational,
            caster,
            crate::spell::cast::CastContext {
                caster: actor_label,
                occurrence,
                owner_scope: "channel:source-native-cast",
                now,
                draw,
            },
        )?;
        let party_heal = if let Some(healing) = &paid.plan.healing {
            let selected = oteryn_gameplay_spell_rules::native_actor_states::focus_healing_target(
                &parameters,
                world.caster_facts(),
                world.member_facts(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            let (actor, _) = world
                .actor_for_id(selected)
                .ok_or(SpellCastDisposition::Rejected)?;
            let amount = healing
                .draw_normal(draw)
                .map_err(|_| SpellCastDisposition::Rejected)?;
            Some((actor, amount))
        } else {
            None
        };
        return Ok(PaidOwnerSelf {
            next: paid.next,
            anchor: paid.anchor,
            ability_variant: None,
            party_heal,
            companion_updates: Vec::new(),
            companions: Vec::new(),
        });
    }
    if matches!(&spell.execution,Execution::NativeProfile(p) if p.spell()["execution"]["native_behavior"]["key"]=="companion_haste")
    {
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
            content.source_digest(),
        );
        let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
            b"oteryn:native-cast-occurrence:v1",
            owned.binding().actor,
            command.game_session_id(),
            command.command_id().get(),
            &[],
        ));
        // These positive SPEED/ATTRIBUTES profiles do not consume shield capacity or
        // PvE damage re-entry flags; those nominal fields confer no such qualification.
        let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now: now.get(),
            base_speed: u16::try_from(before.owned_base_speed())
                .map_err(|_| SpellCastDisposition::Rejected)?,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: decision,
        };
        let paid = crate::spell::companion_execution::prepare_haste_owner_cast_with_caster(
            runtime,
            room.movement_cells(),
            before,
            spell,
            operational,
            caster,
            owned.binding().actor,
            command.game_session_id(),
            oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::speed_term(
                owned.equipment(),
                content,
            ),
            &facts,
            draw,
        )?;
        return Ok(PaidOwnerSelf {
            next: paid.next,
            anchor: paid.anchor,
            ability_variant: None,
            party_heal: None,
            companion_updates: paid.companion_updates,
            companions: paid.companions,
        });
    }
    let paid = crate::spell::cast::prepare_source_self_cast_with_caster(
        before,
        spell,
        book,
        operational,
        caster,
        crate::spell::cast::CastContext {
            caster: actor_label,
            owner_scope: "channel-owner",
            occurrence,
            now,
            draw,
        },
    )?;
    Ok(PaidOwnerSelf {
        next: paid.next,
        anchor: paid.anchor,
        ability_variant: paid.ability_variant,
        party_heal: None,
        companion_updates: Vec::new(),
        companions: Vec::new(),
    })
}

pub fn cell(p: TilePosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

pub fn offset(p: TilePosition, dx: i32, dy: i32) -> Result<TilePosition, SpellCastDisposition> {
    cast_plans::offset(plan_position(p), dx, dy)
        .map(cast_position)
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn direction(facing: MovementFacing) -> Direction {
    match facing {
        MovementFacing::North => Direction::North,
        MovementFacing::East => Direction::East,
        MovementFacing::South => Direction::South,
        MovementFacing::West => Direction::West,
    }
}

pub fn delta(d: Direction) -> (i32, i32) {
    match d {
        Direction::North => (0, -1),
        Direction::East => (1, 0),
        Direction::South => (0, 1),
        Direction::West => (-1, 0),
        Direction::NorthWest => (-1, -1),
        Direction::NorthEast => (1, -1),
        Direction::SouthEast => (1, 1),
        Direction::SouthWest => (-1, 1),
    }
}

pub fn source_intent(intent: &SpellCastIntent) -> Value {
    json!({"index":intent.spell.get(),
    "target":match intent.target {SpellTarget::None=>json!(["none"]),
        SpellTarget::AttackTarget=>json!(["attack"]),SpellTarget::SelfOrigin=>json!(["self_origin"]),SpellTarget::Position(p)=>json!(["position",p.x,p.y,p.floor])},
    "aim":intent.aim_at_target})
}

pub fn source_cast_intent(intent: &SpellCastIntent, rune: Option<&ItemSpellCastIntent>) -> Value {
    let mut source = source_intent(intent);
    if let Some(rune) = rune {
        source["rune"] = json!({"instance":rune.rune_item_instance,
            "expected_state_revision":rune.expected_state_revision});
        if let Some(target) = rune.target_item {
            source["target_item"] = json!({"instance":target.item_instance,"expected_state_revision":target.expected_state_revision});
        }
    }
    source
}

pub fn source_parameter_intent(
    intent: &SpellCastIntent,
    parameter: &ParameterSpellCastIntent,
) -> Result<Value, SpellCastDisposition> {
    if parameter.intent != *intent || intent.target != SpellTarget::None || intent.aim_at_target {
        return reject();
    }
    let mut value = source_intent(intent);
    value["parameter_v2_bytes"] = json!(
        encode_parameter_spell_cast_intent(parameter)
            .map_err(|_| SpellCastDisposition::Rejected)?
    );
    Ok(value)
}

pub fn source_original_intent(
    intent: &SpellCastIntent,
    rune: Option<&ItemSpellCastIntent>,
    parameter: Option<&ParameterSpellCastIntent>,
) -> Result<Value, SpellCastDisposition> {
    match parameter {
        Some(p) if rune.is_none() => source_parameter_intent(intent, p),
        Some(_) => reject(),
        None => Ok(source_cast_intent(intent, rune)),
    }
}

/// Exact retained original input resolves before clock/current-target/cost reads or RNG.
/// A retry whose spell/target/aim changed cannot reuse another command's receipt.
pub fn replay(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    caster: ExactActorRef,
    character: CharacterId,
    lease: u64,
    command: CommandRef,
    intent: &SpellCastIntent,
) -> Result<Option<CombatBatchReceipt>, Error> {
    replay_with_rune(
        runtime, states, caster, character, lease, command, intent, None, None, None, &mut None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub fn replay_with_rune(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    caster: ExactActorRef,
    character: CharacterId,
    lease: u64,
    command: CommandRef,
    intent: &SpellCastIntent,
    rune: Option<&ItemSpellCastIntent>,
    legacy: Option<&LegacyRuneUse>,
    parameter: Option<&ParameterSpellCastIntent>,
    parameter_output: &mut Option<ParameterSpellCastResult>,
) -> Result<Option<CombatBatchReceipt>, Error> {
    let Some(batch) = runtime.retained_spell_batch(caster, character, lease, command)? else {
        return Ok(None);
    };
    let saved: Value = serde_json::from_slice(&batch.binding).map_err(|_| Error::InvalidBatch)?;
    let legacy_binding = legacy
        .map(LegacyRuneUse::binding)
        .transpose()
        .map_err(|_| Error::CommandConflict)?;
    if saved["legacy_rune_use"]
        != legacy_binding
            .map(|bytes| json!(bytes))
            .unwrap_or(Value::Null)
        || saved["intent"]
            != source_original_intent(intent, rune, parameter)
                .map_err(|_| Error::CommandConflict)?
    {
        return Err(Error::CommandConflict);
    }
    let private_result = if parameter.is_some() {
        let bytes: Vec<u8> = serde_json::from_value(saved["parameter_result"].clone())
            .map_err(|_| Error::InvalidBatch)?;
        Some(decode_parameter_spell_cast_result(&bytes).map_err(|_| Error::InvalidBatch)?)
    } else {
        None
    };
    let staged = runtime.stage_spell_batch(&batch)?;
    if staged.will_apply() {
        return Err(Error::InvalidBatch);
    }
    let receipt = commit_owner_batch(runtime, states, staged, None)?;
    *parameter_output = private_result;
    Ok(Some(receipt))
}

/// Only this constructor reads the flags: source tile metadata plus locked actual Item rows.
/// A refusal stands only on a transaction that still answers. The reads fold a failed statement
/// into `Rejected`; when the pass deadline (`transaction_timeout`) or a lost connection ended the
/// statement, PostgreSQL refuses every later one, and the cast stays pending for a new pass.
pub async fn refusal_on_live_transaction(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<(), crate::durability::DurabilityError> {
    sqlx::query("SELECT 1")
        .execute(&mut **tx)
        .await
        .map(|_| ())
        .map_err(|_| crate::durability::DurabilityError::Unavailable)
}

/// A position the map does not hold.
pub const OUTSIDE_MAP: TileFlags = TileFlags {
    projectile: false,
    solid: false,
    floor_change: false,
    protection: false,
    present: false,
};

/// The flags of a tile, and whether its static map fact alone blocks.
pub fn tile_flags(facts: CombatTileFacts) -> (TileFlags, bool) {
    (
        TileFlags {
            projectile: facts.blocks_projectile,
            solid: facts.blocks_movement,
            floor_change: facts.floor_change,
            protection: facts.protection_zone,
            present: facts.ground_present,
        },
        facts.immovable_block_solid,
    )
}

/// What a cast reads before the guarded span.
#[derive(Default)]
pub struct PlannedReads {
    pub tiles: BTreeSet<TilePosition>,
    /// The PvP rule is asked about the players on these tiles.
    pub players_on: BTreeSet<TilePosition>,
}

/// ARCH-SPELL-LOCK-2 §1.5: the tiles to read before the guarded span: those of the attempt this
/// pass resumes, else those a preparation would read now, and always the caster's own. A cast
/// whose plan is refused or belongs to another owner reads the rest in place.
#[allow(clippy::too_many_arguments)]
pub fn plan_reads(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    spell: &SpellDefinition,
    intent: &SpellCastIntent,
    named: bool,
    actor: ExactActorRef,
    attack_target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    now: SemanticTimeMicros,
    pending: Option<&PendingNativeCast>,
) -> PlannedReads {
    let mut planned = if let Some(attempt) = pending {
        PlannedReads {
            tiles: attempt.prepared.tile_facts.keys().copied().collect(),
            ..PlannedReads::default()
        }
    } else if named
        || native_companion_item_cast::direct_applicable(spell)
        || native_world_item_cast::applicable(spell)
        || is_source_self(spell)
    {
        PlannedReads::default()
    } else if ordinary_combat::applicable(spell) {
        ordinary_combat::planned_reads(runtime, states, spell, intent, actor, attack_target, now)
            .unwrap_or_default()
    } else {
        PlannedReads {
            tiles: preparation::planned_tiles(
                runtime,
                states,
                spell,
                intent,
                actor,
                attack_target,
                now,
            )
            .unwrap_or_default(),
            ..PlannedReads::default()
        }
    };
    if pending.is_none()
        && let Ok(roster) = cast_roster(runtime, actor)
    {
        let carnage = outgoing_charms::carnage_tiles(runtime, states, actor, &roster, |at| {
            planned.tiles.contains(at)
        });
        planned.tiles.extend(carnage);
    }
    if let Ok(caster) = runtime.read_actor_position(actor) {
        planned.tiles.insert(tile(caster.position()));
    }
    planned
}

/// Whether the World's field policy is still the one the cast's fields were chosen under. A
/// failed read is an error: the caller may write nothing more on that transaction.
pub async fn field_policy_is_current(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    expected: Option<&str>,
) -> Result<bool, DurabilityError> {
    let Some(expected) = expected else {
        return Ok(true);
    };
    Ok(
        crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
            tx,
            root,
            authority.runtime_scope(),
            authority.scope_generation(),
        )
        .await?
        .is_some_and(|current| current.bind(&*tx).revision() == expected),
    )
}

/// How often a cast may release its Channel guards for a read the guarded span misses. After
/// that the span reads the rest in place, so a cast in a moving crowd still ends.
pub const SPAN_REREADS: u8 = 2;

/// ARCH-SPELL-LOCK-2 §1.5: what one round of the guarded span needs from the database. It is
/// planned under the Channel guards and read without them.
pub struct SpanReads {
    pub tiles: Option<(PreparedProjectileMap, BTreeSet<TilePosition>)>,
    pub players: Vec<crate::gameplay_transport::pvp_live::PreparedPvpTarget>,
    /// The other players of the Channel, for a cast that asks for the caster's party.
    pub party: Option<Vec<(CurrentPartyPresence, [u8; 16])>>,
    pub taints: Option<CurrentVisibleActorObservation>,
}

/// A refused read leaves its fact to the guarded span; a failed statement ends the transaction.
pub fn unless_failed(result: Result<(), SpellItemError>) -> Result<(), DurabilityError> {
    match result {
        Err(
            SpellItemError::Database(_) | SpellItemError::Durability(DurabilityError::Database(_)),
        ) => Err(DurabilityError::Unavailable),
        Ok(()) | Err(_) => Ok(()),
    }
}

/// Canary 99902524 map.cpp 845–949: endpoint-exclusive u16 Wu accumulator.
/// The third tuple member is the source last-diagonal-step obstruction exemption.
pub fn sight_steps(
    a: TilePosition,
    b: TilePosition,
) -> Result<Vec<(TilePosition, bool)>, SpellCastDisposition> {
    crate::spell::world_execution::source_sight_steps(cell(a), cell(b))
        .map(|steps| {
            steps
                .into_iter()
                .map(|(p, near)| {
                    (
                        TilePosition {
                            x: p.x,
                            y: p.y,
                            floor: p.floor,
                        },
                        near,
                    )
                })
                .collect()
        })
        .map_err(|_| SpellCastDisposition::Rejected)
}

/// Geometry is read from the already closed native recipe, independent of tile permission.
pub fn area_candidates(
    parameters: &Value,
    origin: TilePosition,
    d: Direction,
) -> Result<BTreeSet<TilePosition>, SpellCastDisposition> {
    cast_plans::area_candidates(parameters, plan_position(origin), delta(d))
        .map(|tiles| tiles.into_iter().map(cast_position).collect())
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn presentation_requests(
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    plan: &NativeCombatPlan,
    profile: &crate::spell::native::CompiledNativeSpell,
    actors: &[LiveActorBinding],
    caster: ExactActorRef,
    monk_impact: Option<&str>,
) -> Result<Vec<crate::spell::spell_presentations::LocatedCueRequest>, SpellCastDisposition> {
    use crate::spell::spell_presentations::CueTarget;
    use crate::spell::spell_presentations::LocatedCueRequest;
    use crate::spell::spell_presentations::QualifiedCueTile;
    let mut result = Vec::new();
    let spell = profile.spell();
    let cast_cue = || {
        spell["presentation"]["cast_cue"]
            .as_str()
            .map(|binding| LocatedCueRequest {
                binding: binding.to_owned(),
                target: CueTarget::Actor(caster),
            })
    };
    let effect = monk_impact.or_else(|| {
        if matches!(
            spell["identity"]["key"].as_str(),
            Some(monk_equipment::SHIELD_BASH | monk_equipment::SHIELD_SLAM)
        ) {
            return Some(crate::spell::spell_presentations::SHIELD_ATTACK_IMPACT);
        }
        spell["execution"]["native_behavior"]["parameters"]["effect_asset_binding"].as_str()
    });
    let Some(effect) = effect else {
        // Divine Empowerment shows its field items and uses the authored cast cue.
        return if spell["execution"]["native_behavior"]["key"] == "owned_field_buff" {
            Ok(cast_cue().into_iter().collect())
        } else {
            reject()
        };
    };
    let actor = |id| {
        actors
            .iter()
            .find(|a| a.source_id == id)
            .map(|a| a.actor)
            .ok_or(SpellCastDisposition::Rejected)
    };
    let mut tiles = BTreeSet::new();
    let mut direct = Vec::new();
    match plan {
        NativeCombatPlan::Combat(p) => match &p.area {
            Some(area) => {
                tiles.extend(area.central_tiles.iter().copied());
                tiles.extend(area.side_tiles.iter().copied());
            }
            None => {
                for hit in &p.hits {
                    if hit.delay_ms == 0 {
                        direct.push(actor(hit.target)?);
                    }
                }
            }
        },
        NativeCombatPlan::MassSpiritMend { area, .. } => {
            tiles.extend(area.central_tiles.iter().copied());
        }
        NativeCombatPlan::MonsterAi { overrides, .. } => {
            for target in overrides {
                if target.delay_ms == 0 {
                    direct.push(actor(target.target)?);
                }
            }
        }
        NativeCombatPlan::Avatar(_) | NativeCombatPlan::ManaShield { .. } => direct.push(caster),
    }
    for target in direct {
        result.push(LocatedCueRequest {
            binding: effect.to_owned(),
            target: CueTarget::Actor(target),
        });
    }
    for position in tiles {
        result.push(LocatedCueRequest {
            binding: effect.to_owned(),
            target: CueTarget::Tile(
                QualifiedCueTile::from_owners(room, runtime, cell(position))
                    .map_err(|_| SpellCastDisposition::Rejected)?,
            ),
        });
    }
    result.extend(cast_cue());
    Ok(result)
}

pub fn timer_requests(
    lowered: &crate::spell::combat_batch::LoweredNativeCombat,
    profile: &crate::spell::native::CompiledNativeSpell,
    occurrence: &AbilityOccurrence,
    position: TilePosition,
    now: SemanticTimeMicros,
) -> Result<Vec<ScheduleRequest>, SpellCastDisposition> {
    let mut requests = Vec::new();
    for deferred in &lowered.delayed {
        let due = now
            .get()
            .checked_add(
                deferred
                    .delay_ms
                    .checked_mul(1000)
                    .ok_or(SpellCastDisposition::Rejected)?,
            )
            .ok_or(SpellCastDisposition::Rejected)?;
        requests.push(ScheduleRequest {
            occurrence: SpellTimerOccurrence {
                command: lowered.batch.command,
                phase: deferred.effect.sub_ordinal,
            },
            due: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(due),
            payload: TimerPayload::NativeOwnerEffect(SavedNativeOwnerEffect {
                binding: CastBinding {
                    spell: profile.clone(),
                    caster: lowered.batch.caster,
                    attacker: lowered.batch.attacker,
                    command: lowered.batch.command,
                    occurrence: occurrence.clone(),
                    parent_binding: lowered.batch.binding.clone(),
                    cast_at: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        now.get(),
                    ),
                    cast_position: position,
                    cast_snapshot: None,
                },
                effect: deferred.effect.clone(),
            }),
        });
    }
    Ok(requests)
}

pub fn timer_preflight(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    batch: &OwnerCombatBatch,
    requests: Vec<ScheduleRequest>,
    stamp: crate::foundation::RuntimeWorkStamp,
) -> Result<ValidatedTimerInstall, SpellCastDisposition> {
    let owner = states
        .spell_timers
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let fence = runtime
        .owner_fence()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let reservation = owner
        .schedule_reservation(fence, stamp, requests)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    owner
        .preflight_install(fence, stamp, batch, reservation)
        .map_err(|_| SpellCastDisposition::Rejected)
}

pub fn cast_occurrence_id(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("native-cast:{hex}")
}

pub fn cast_occurrence_bytes(
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
) -> [u8; 16] {
    nonce(
        b"oteryn:native-cast-occurrence:v1",
        actor,
        session,
        command,
        &[],
    )
}

pub fn nonce(
    tag: &[u8],
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
    extra: &[u8],
) -> [u8; 16] {
    use sha2::Digest;
    use sha2::Sha256;
    let hash = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command.to_be_bytes())
        .chain_update(extra)
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    bytes[6] = (bytes[6] & 15) | 0x70;
    bytes[8] = (bytes[8] & 63) | 0x80;
    bytes
}

pub fn source_cost_request(
    prepared: &PreparedNativeCombatCast,
    spell: &SpellDefinition,
) -> Result<crate::durability::spell_items_abi::SpellItemTransactionRequest, SpellCastDisposition> {
    use crate::durability::spell_items_abi::SourceCasterOrigin;
    use crate::durability::spell_items_abi::SpellItemTransactionRequest;
    let b = prepared.batch();
    let profile = spell
        .authored
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let cost = crate::spell::companion_lifecycle::familiar_cost_binding(
        &prepared.before,
        &prepared.paid,
        b.anchor.as_ref().ok_or(SpellCastDisposition::Rejected)?,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let transaction_id = nonce(
        b"oteryn:native-cast-source:v1",
        b.caster,
        b.command.game_session_id(),
        b.command.command_id().get(),
        &[],
    );
    Ok(SpellItemTransactionRequest {
        swing_ordinal: None,
        command: b.command,
        spell: crate::durability::item_mint::TypedDefinitionRef {
            family: "Spell".into(),
            production_key: profile.header.identity.key.clone(),
            revision_ref: profile.header.identity.revision.clone(),
        },
        catalog_digest: prepared.facts_binding.content_digest,
        transaction_id,
        event_id: nonce(
            b"oteryn:native-cast-effects:v1",
            b.caster,
            b.command.game_session_id(),
            b.command.command_id().get(),
            format!("{b:?}").as_bytes(),
        ),
        cost,
        caster_origin: Some(SourceCasterOrigin {
            actor: b.caster,
            character_lease_generation: b.current_lease_generation,
        }),
        operations: prepared.item_operations.clone(),
        direct_companion: prepared.direct_companion.as_ref().map(|companion|
            crate::durability::spell_item_transaction::PreparedDirectCompanionAcquisition::from_reservation(
                transaction_id, &companion.reservation)).transpose().map_err(|_| SpellCastDisposition::Rejected)?,
        companion: prepared.corpse_companion.as_ref().map(|companion| {
            crate::durability::spell_item_transaction::PreparedCompanionAcquisition::from_spawn(
                transaction_id,
                &companion.spawn,
            )
        }).transpose().map_err(|_| SpellCastDisposition::Rejected)?,
    })
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CAST_OWNER_LOCK_WAIT: std::sync::Arc<tokio::sync::Notify>;
    pub static SPELL_LANE_WAIT: std::sync::Arc<tokio::sync::Notify>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn check_cast_owner_lock_wait<T>(
    root: &crate::durability::DurabilityRoot,
    guard: tokio::sync::MutexGuard<'_, impl Sized>,
    cast: impl std::future::Future<Output = T>,
) -> Result<T, Box<dyn std::error::Error>> {
    CAST_OWNER_LOCK_WAIT
        .scope(std::sync::Arc::new(tokio::sync::Notify::new()), async {
            let mut cast = std::pin::pin!(cast);
            let wait =
                CAST_OWNER_LOCK_WAIT.with(|notify| std::sync::Arc::clone(notify).notified_owned());
            tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, async {
                tokio::select! {
                    biased;
                    _ = &mut cast => Err("cast ended before reaching its owner lock"),
                    () = wait => Ok(()),
                }
            })
            .await??;
            assert!(
                root.is_ready(),
                "cast took the sole holder before its owner lock"
            );
            drop(guard);
            tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, cast)
                .await
                .map_err(|_| "cast stalled after owner lock release".into())
        })
        .await
}

/// The cast a [`SpanReads`] is planned for.
pub struct SpanCast<'a> {
    pub active: &'a crate::content::ActiveGeneration,
    pub room: &'a QualifiedNativeEntryRoom,
    pub spell: &'a SpellDefinition,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
}

impl SpanCast<'_> {
    pub fn plan(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        planned: PlannedReads,
        pending: Option<&PendingNativeCast>,
    ) -> SpanReads {
        let (actor, session) = (self.actor, self.session);
        let players = crate::gameplay_transport::pvp_live::PvpPairReads::plan(
            runtime,
            states,
            self.room,
            objects,
            (actor, session),
            |position| planned.players_on.contains(&tile(position)),
        );
        let party = self
            .asks_for_party(runtime, states, pending)
            .then(|| self.present_players(runtime, states));
        SpanReads {
            tiles: PreparedProjectileMap::new(self.room, runtime, objects)
                .ok()
                .map(|map| (map, planned.tiles)),
            players,
            party,
            taints: if pending.is_none() {
                crate::gameplay_transport::soul_war_callbacks::player_source::plan_command_source(
                    self.active,
                    self.room,
                    runtime,
                    actor,
                    session,
                )
            } else {
                None
            },
        }
    }

    pub fn asks_for_party(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        pending: Option<&PendingNativeCast>,
    ) -> bool {
        if let Some(attempt) = pending {
            return attempt.prepared.party.is_some();
        }
        matches!(self.spell.execution, Execution::PartyBuff(_))
            || may_heal_player(self.spell)
            || states
                .get(runtime, self.actor, self.session)
                .is_some_and(|state| {
                    matches!(
                        state.source_party_vocation(),
                        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
                    )
                })
    }

    pub fn present_players(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Vec<(CurrentPartyPresence, [u8; 16])> {
        states
            .actors
            .iter()
            .filter(|(actor, _, _)| *actor != self.actor)
            .filter_map(|(actor, session, _)| {
                let lease = runtime.bound_attacker_lease(*actor, *session).ok()?;
                let presence = CurrentPartyPresence::qualify(runtime, *actor, *session)?;
                Some((presence, *lease.character_id().as_bytes()))
            })
            .collect()
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn queued_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        self.queued_spell_lane().await.ok()
    }

    pub async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        self.wait_for_spell_lane(false).await
    }

    pub async fn wait_for_spell_lane(
        &self,
        bounded: bool,
    ) -> Result<SpellLanePermit, DurabilityError> {
        use crate::durability::CheckoutOutcome;
        use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            // A first-run command has no holder deadline, so without the budget's deadline it
            // waits for a lane that another writer holds until that writer releases it. A
            // cancelled wait leaves the lane as it was.
            let attempt: std::pin::Pin<Box<dyn std::future::Future<Output = _> + Send + '_>> =
                if bounded {
                    Box::pin(crate::durability::with_holder_deadline(
                        budget.deadline,
                        self.host.try_spell_lane_permit(),
                    ))
                } else {
                    self.host.try_spell_lane_permit()
                };
            let (attempt, flagged) =
                oteryn_gameplay_dispatch_core::gameplay_transport::observe_parking(attempt).await;
            let error = match attempt.checkout_outcome() {
                // A holder refusal that a later attempt recovered from must not park, and so
                // repeat, the command which now runs under this permit.
                CheckoutOutcome::Acquired(permit) => return Ok(permit),
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => {
                    crate::durability::note_refused_lane_wait();
                    DurabilityError::HolderBusy(busy)
                }
                CheckoutOutcome::Failed(error) => error,
            };
            if let Some(busy) = flagged {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
            }
            return Err(error);
        }
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Retry the retained original before durable control loss removes its current
    /// source authority. Pending keeps the actor and original command outstanding. The lane
    /// comes first, so an attempt parked in `unresolved` is resolved before the marker is read.
    pub async fn reconcile_pending_native_for_control_loss<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<NativeCastDispatch> {
        let Some(mut permit) = self.host.optional_spell_lane_permit().await else {
            return self
                .states
                .spell_states
                .lock()
                .await
                .has_pending_native(actor, session)
                .then_some(NativeCastDispatch::Pending);
        };
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_native
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.command.command_id().get(), p.intent.clone()))
        };
        let (command, (intent, rune, parameter, legacy)) = original?;
        let result = self
            .host
            .cast_native_combat_inner(
                actor,
                session,
                command,
                &intent,
                rune,
                legacy,
                parameter,
                &mut None,
                access,
                true,
                Some(&mut permit),
            )
            .await;
        if self
            .states
            .spell_states
            .lock()
            .await
            .has_pending_native(actor, session)
        {
            Some(NativeCastDispatch::Pending)
        } else {
            Some(result)
        }
    }

    /// A missing registered source owner is passed explicitly by the caller and
    /// remains unknown. No default Premium, learned spell or Wheel grant is added.
    pub async fn cast_native_combat<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> NativeCastDispatch {
        self.host
            .cast_native_combat_inner(
                actor, session, command_id, intent, None, None, None, &mut None, access, false,
                None,
            )
            .await
    }

    /// The live session and Character fence of a cast, read before the cast takes the lane.
    pub async fn read_cast_fence(
        &self,
        session: GameSessionId,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        CharacterAuthorityError,
    > {
        use crate::durability::character_progression::CurrentCharacterGameplayFence;
        use crate::durability::fresh_admission::FreshAdmissionStore;
        let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await?;
        if current.session_state() != crate::foundation::GameSessionState::Active {
            return Ok(None);
        }
        let Ok(character) =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return Ok(None);
        };
        let record = self
            .root
            .read_current_character(self.character, character)
            .await?;
        Ok(Some(CurrentCharacterGameplayFence {
            character_id: character,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: record.revision,
        }))
    }

    /// [`Self::read_cast_fence`], repeated on a busy holder within one command window if the
    /// caller `waits`.
    pub async fn read_cast_fence_in_turn(
        &self,
        session: GameSessionId,
        waits: bool,
    ) -> Result<
        Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
        CharacterAuthorityError,
    > {
        use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
        let budget = waits.then(|| AdmissionRetryBudget::for_command(self.root));
        loop {
            let read = self.read_cast_fence(session).await;
            let busy = matches!(&read, Err(CharacterAuthorityError::Unavailable(error))
                if error.is_holder_unavailable());
            let repeats = match &budget {
                Some(budget) if busy => {
                    budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                }
                _ => false,
            };
            if !repeats {
                return read;
            }
        }
    }

    /// Answers a cast which could not reach its owner write. Contention refuses a fresh
    /// foreground cast or rune. A refused rune also flags the busy holder, so its command
    /// repeats within its window. Any other error, and every retained original, keeps its command.
    pub async fn settle_unreached_cast(
        &self,
        caller: CastCaller,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        if caller != CastCaller::Reconcile && is_cast_contention(error) {
            let settled = self
                .refuse_unstarted_native_cast(exit, actor, command, native)
                .await;
            if caller == CastCaller::Rune
                && matches!(settled, NativeCastDispatch::Outcome(_))
                && let CharacterAuthorityError::Unavailable(error) = error
            {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout_ref(error);
            }
            return settled;
        }
        caller.keep_pending(exit, authority_error_token(error))
    }

    /// [`Self::settle_unreached_cast`] for a rune step before the cast itself.
    pub async fn settle_unreached_rune(
        &self,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> NativeCastDispatch {
        let (Some(native), Ok(command)) = (
            self.active_generation
                .and_then(|active| active.native_gameplay()),
            crate::foundation::CommandId::new(command_id),
        ) else {
            return CastCaller::Rune.keep_pending(exit, authority_error_token(error));
        };
        let command = CommandRef::new(session, command);
        self.settle_unreached_cast(CastCaller::Rune, exit, error, actor, command, native)
            .await
    }

    /// A failed read can refuse a fresh cast, but an original cast may
    /// already have a retained attempt or a committed result to replay.
    pub async fn refuse_unstarted_native_cast(
        &self,
        exit: &'static str,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        let session = command.game_session_id();
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_ok()
            && runtime.content_pin().server_artifact_digest() == native.source_digest()
            && !states.has_pending_spell_commit(actor, session)
            && let Ok(lease) = runtime.bound_attacker_lease(actor, session)
            && matches!(
                runtime.retained_spell_batch(
                    actor,
                    lease.character_id(),
                    lease.generation(),
                    command
                ),
                Ok(None)
            )
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=spell_cast_refused_unstarted exit={exit}"
            ));
            NativeCastDispatch::Outcome(oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome::rejected())
        } else {
            CastCaller::Foreground.keep_pending(exit, "original_unsettled")
        }
    }

    /// Gated legacy USE port: the current Item owner resolves the revision for a fresh
    /// direct source; a retained attempt keeps its original instance and revision.
    pub async fn cast_rune_item<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        rune: &ItemSpellCastIntent,
        legacy: LegacyRuneUse,
        access: &A,
    ) -> NativeCastDispatch {
        if self
            .spells
            .indexed(rune.intent.spell)
            .is_some_and(crate::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::applicable)
        {
            return self
                .host.cast_native_combat_inner(
                    actor,
                    session,
                    command_id,
                    &rune.intent,
                    Some(*rune),
                    Some(legacy),
                    None,
                    &mut None,
                    access,
                    false,
                    None,
                )
                .await;
        }
        let mut permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => {
                return self
                    .settle_unreached_rune("rune_lane", &error.into(), actor, session, command_id)
                    .await;
            }
        };
        let mut rune = *rune;
        if rune.expected_state_revision == 0 {
            rune.expected_state_revision = match self
                .host
                .current_legacy_rune_revision(&permit, actor, session, command_id, &rune, &legacy)
                .await
            {
                Ok(revision) => revision,
                Err(outcome) => {
                    if matches!(&outcome, NativeCastDispatch::Outcome(cast)
                        if cast.disposition == SpellCastDisposition::Rejected)
                    {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_refused(
                            command_id,
                            "rune_revision_unread",
                        );
                    }
                    return outcome;
                }
            };
        }
        self.host
            .cast_native_combat_inner(
                actor,
                session,
                command_id,
                &rune.intent,
                Some(rune),
                Some(legacy),
                None,
                &mut None,
                access,
                false,
                Some(&mut permit),
            )
            .await
    }

    pub async fn cast_named_player_parameters<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        parameter: &ParameterSpellCastIntent,
        access: &A,
    ) -> crate::gameplay_transport::actor_spell::parameter_cast::ParameterCastDispatch {
        let mut output = None;
        let cast = self
            .host
            .cast_native_combat_inner(
                actor,
                session,
                command_id,
                &parameter.intent,
                None,
                None,
                Some(parameter.clone()),
                &mut output,
                access,
                false,
                None,
            )
            .await;
        crate::gameplay_transport::actor_spell::parameter_cast::ParameterCastDispatch {
            cast,
            result: output,
        }
    }
}

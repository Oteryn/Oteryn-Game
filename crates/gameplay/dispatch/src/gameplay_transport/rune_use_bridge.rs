//! Gated legacy USE adapter: current carried custody selects the existing Rune caster.
//! Child modules compose native replay and current Item revision resolution;
//! the spell executor, payment and retained-batch cache remain with their owners.

#[path = "rune_use_bridge/from_memory.rs"]
mod from_memory;
#[path = "rune_use_bridge/replay.rs"]
mod replay;
#[path = "rune_use_bridge/revision.rs"]
mod revision;
pub use from_memory::CarriedRuneSource;
pub(super) use from_memory::dispatch as dispatch_from_memory;
pub(super) use replay::bind_batch;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "rune_use_bridge/source_positions_tests.rs"]
mod source_positions_tests;

use super::ComposedFreshAdmission;
use super::actor_spell::NativeCastDispatch;
use super::capabilities::SelectedCapabilities;
use super::connection::{EarnedNotice, FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use super::world_spatial::SessionVisibility;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::ItemTransferError;
use crate::durability::item_use::ItemUseError;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::spell::SpellDefinition;
use oteryn_gameplay_spell_rules::dispatch_plans::rune_use::{
    direct_rune, player_support_rune, selects_player_for_damage,
};
use oteryn_protocol_oteryn::actor_spell::{
    SpellCastDisposition, SpellCastIntent, SpellTarget, SpellTargetPosition,
};
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_RUNE_USE_V1, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU32;

// Deterministic cancellation points on the real native writer. No alternate
// payment/installation implementation exists in the fixture.
#[cfg(test)]
pub(super) mod test_faults {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Read {
        Group,
        Corpse,
        Reconnect,
        Tile,
        Rune,
        Caster,
        Expert,
        ItemsBusy,
    }

    #[derive(Default)]
    pub(in crate::gameplay_transport) struct ReadPause {
        pub reached: Notify,
        pub resume: Notify,
    }

    thread_local! {
        static READ_PAUSE: RefCell<Option<(Read, Arc<ReadPause>)>> = const { RefCell::new(None) };
    }

    pub(in crate::gameplay_transport) fn pause_after(read: Read) -> Arc<ReadPause> {
        let pause = Arc::new(ReadPause::default());
        READ_PAUSE.set(Some((read, Arc::clone(&pause))));
        pause
    }

    pub(in crate::gameplay_transport) async fn after_read(read: Read) {
        let pause = READ_PAUSE.with_borrow_mut(|slot| {
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == read) {
                slot.take().map(|(_, pause)| pause)
            } else {
                None
            }
        });
        if let Some(pause) = pause {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }

    thread_local! {
        static TILE_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    thread_local! {
        static GUARDED_TILE_SQL: Cell<u32> = const { Cell::new(0) };
    }

    /// Counts a tile a cast read from the database while it held the Channel guards.
    pub(in crate::gameplay_transport) fn count_guarded_tile_sql() {
        GUARDED_TILE_SQL.set(GUARDED_TILE_SQL.get() + 1);
    }

    pub(in crate::gameplay_transport) fn take_guarded_tile_sql() -> u32 {
        GUARDED_TILE_SQL.replace(0)
    }

    /// Counts a cast's guarded tile read: answered from its prefetch, or missing from it.
    pub(in crate::gameplay_transport) fn count_tile_read(prefetched: bool) {
        let (served, in_place) = TILE_READS.get();
        TILE_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, missing.
    pub(in crate::gameplay_transport) fn take_tile_reads() -> (u32, u32) {
        TILE_READS.replace((0, 0))
    }

    thread_local! {
        static PAIR_READS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    /// Counts a cast's PvP check of one player: answered from its prefetch, or read in place.
    pub(in crate::gameplay_transport) fn count_pair_read(prefetched: bool) {
        let (served, in_place) = PAIR_READS.get();
        PAIR_READS.set(if prefetched {
            (served + 1, in_place)
        } else {
            (served, in_place + 1)
        });
    }

    /// The counts since the last call: prefetched, in place.
    pub(in crate::gameplay_transport) fn take_pair_reads() -> (u32, u32) {
        PAIR_READS.replace((0, 0))
    }

    /// Pauses the first two rune Item reads (revision lookup, cast reservation).
    pub(in crate::gameplay_transport) type ReadBarrier = (
        std::sync::atomic::AtomicUsize,
        tokio::sync::Notify,
        tokio::sync::Notify,
    );
    tokio::task_local! {
        pub(in crate::gameplay_transport) static RUNE_READ_BARRIER: Arc<ReadBarrier>;
    }

    pub(in crate::gameplay_transport) async fn pause_rune_read() {
        if let Ok(barrier) = RUNE_READ_BARRIER.try_with(Arc::clone)
            && barrier.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2
        {
            barrier.1.notify_one();
            barrier.2.notified().await;
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(in crate::gameplay_transport) enum Point {
        BeforeCommit,
        AfterCommit,
    }
    thread_local! {
        static STOP: Cell<Option<Point>> = const { Cell::new(None) };
    }
    pub(in crate::gameplay_transport) fn arm(point: Point) {
        STOP.set(Some(point));
    }
    pub(in crate::gameplay_transport) fn take(point: Point) -> bool {
        if STOP.get() == Some(point) {
            STOP.set(None);
            true
        } else {
            false
        }
    }
}

/// More columns and rows than the view rule of [`super::attack::sees`] reaches.
const RUNE_VIEW_REACH: u16 = 32;

/// The exact original USE and resolved creature survive native pending/replay handling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRuneUse {
    pub(super) original: UseIntent,
    pub(super) creature: Option<EntityRef>,
    pub(super) fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

impl LegacyRuneUse {
    pub(super) fn targets_player(&self, runtime: &ChannelRuntimeV1, selected: u64) -> bool {
        self.creature.is_some_and(|resolved| {
            let matches_request = match self.original.use_with {
                Some(wanted) => wanted == resolved,
                None => self.original.use_with_position.is_some(),
            };
            matches_request
                && runtime
                    .visible_players_and_npcs()
                    .players
                    .iter()
                    .any(|player| {
                        u64::from(player.actor.actor_local_id()) == selected
                            && player.actor.placement_identity() == resolved.identity
                            && player.generation == resolved.generation
                    })
        })
    }

    pub(super) fn targets_protected_actor(
        &self,
        runtime: &ChannelRuntimeV1,
        selected: u64,
    ) -> bool {
        self.original
            .use_with
            .zip(self.creature)
            .is_some_and(|(wanted, resolved)| {
                wanted == resolved
                    && runtime
                        .placed_actor_named(resolved.identity)
                        .is_some_and(|actor| {
                            u64::from(actor.actor_local_id()) == selected
                                && actor.actor_local_generation() == resolved.generation
                                && runtime.contains_live_creature(actor)
                                && runtime.is_protected_boss_actor(actor)
                        })
            })
    }

    pub(super) fn binding(
        &self,
    ) -> Result<Vec<u8>, oteryn_protocol_oteryn::world_object::WorldObjectError> {
        // The original was decoded by the same bounded codec at ingress.
        encode_item_use_intent(&self.original)
    }
}

pub(super) async fn routes(
    authority: &impl FreshAdmissionAuthority,
    intent: &UseIntent,
    selected: &SelectedCapabilities,
    items: Option<&SessionItemView>,
    containers: Option<&super::container_view::ContainerViewState>,
) -> bool {
    if !selected.contains(CAPABILITY_RUNE_USE_V1) || intent.use_with_map_item.is_some() {
        return false;
    }
    // A targeted use goes to the authority, which refuses a missing or non-rune source.
    if intent.use_with.is_some() || intent.use_with_position.is_some() {
        return matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        );
    }
    // A plain use reaches the bridge only for a rune source, so other carried uses keep
    // their own routes.
    let definition = match intent.target {
        UseTarget::Item(handle) => items.and_then(|items| {
            let key = items.resolve(handle)?;
            items
                .projected_definition(key)
                .or_else(|| containers?.projected_definition(key))
        }),
        _ => None,
    };
    match definition {
        Some(definition) => authority.is_rune_use_source(definition).await,
        None => false,
    }
}

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
    visibility: Option<&SessionVisibility>,
    selected: &SelectedCapabilities,
) -> Option<UseOutcome> {
    let key = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| {
            v.resolve(handle).filter(|key| {
                intent.use_with.is_some()
                    || intent.use_with_position.is_some()
                    || v.is_backpack_entry(key)
            })
        }),
        _ => None,
    };
    let visible = shown(&intent, visibility);
    authority
        .use_rune(
            actor,
            command,
            intent,
            key,
            visible,
            selected.contains(oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1),
        )
        .await
}

/// The player only aims at a creature that it was shown.
fn shown(intent: &UseIntent, visibility: Option<&SessionVisibility>) -> bool {
    intent
        .use_with
        .is_none_or(|entity| visibility.is_some_and(|v| v.shows(entity)))
}

/// A USE without any target beside the item itself.
const fn is_plain(intent: &UseIntent) -> bool {
    intent.use_with.is_none()
        && intent.use_with_map_item.is_none()
        && intent.use_with_position.is_none()
}

/// Repeats a read of a rune use while the holder is busy, within the deadline of the command.
/// Each read keeps its own turn, so a busy one does not start the reads before it again. A busy
/// holder that outlasts the deadline parks the command: nothing was issued, so no refusal of the
/// rune is true. Any other failure is recorded as a failed read.
pub(super) async fn read_while_busy<T, E>(
    root: &crate::durability::DurabilityRoot,
    failure: impl Fn(E) -> Option<DurabilityError>,
    mut read: impl AsyncFnMut() -> Result<T, E>,
) -> Option<T> {
    let budget = super::AdmissionRetryBudget::for_item_command(root);
    loop {
        let busy = match read().await {
            Ok(value) => return Some(value),
            Err(error) => failure(error)
                .as_ref()
                .and_then(super::repeatable_read_refusal),
        };
        let Some(busy) = busy else {
            super::command_write::record_read_failed();
            return None;
        };
        if !budget
            .retries_unavailable(super::AdmissionRefusal::Unavailable)
            .await
        {
            super::park_command(busy);
            return None;
        }
    }
}

fn backpack_failure(error: ItemTransferError) -> Option<DurabilityError> {
    match error {
        ItemTransferError::Unavailable(error) => Some(error),
        _ => None,
    }
}

fn inventory_failure(error: ItemUseError) -> Option<DurabilityError> {
    match error {
        ItemUseError::Unavailable(error) => Some(error),
        _ => None,
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneRouting {
    additional_carriers: [u32; 4],
    without_field_capability: [u32; 9],
    chameleon: u32,
    intense_healing: u32,
    paralyze: u32,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static RUNES: std::sync::LazyLock<RuneRouting> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/abilities/rune-routing.json"
    ))
    .expect("invalid embedded rune-routing")
});

#[test]
fn loads_rune_routing() {
    assert!(
        RUNES
            .additional_carriers
            .iter()
            .all(|id| RUNES.without_field_capability.contains(id))
            && RUNES
                .without_field_capability
                .contains(&RUNES.intense_healing)
    );
}

/// The rune spell of a carried item that this bridge casts.
fn rune_of<'a>(
    spells: &'a crate::spell::SpellBook,
    native: &crate::content::native_gameplay::NativeGameplayState,
    definition: &crate::durability::item_mint::TypedDefinitionRef,
    plain_use: bool,
) -> Option<&'a SpellDefinition> {
    native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .and_then(|p| p.record().production_binding.external_id.parse().ok())
        .and_then(|id| spells.rune(id))
        .filter(|s| {
            (direct_rune(s) && !(plain_use && player_support_rune(s)))
                || matches!(s.carrier, crate::spell::Carrier::Rune {item,..} if RUNES.additional_carriers.contains(&item))
        })
}

/// A rune that only a client with the field runes capability may use.
fn needs_field_runes(spell: &SpellDefinition) -> bool {
    !player_support_rune(spell)
        && !selects_player_for_damage(spell)
        && !matches!(spell.carrier,crate::spell::Carrier::Rune {item,..} if RUNES.without_field_capability.contains(&item))
}

/// What the live state of the caster refuses before a fresh rune looks for its target.
fn caster_refusal(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    state: &crate::spell::cast::PlayerSpellState,
    spell: &SpellDefinition,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> Option<UseDisposition> {
    if let Some(gate) =
        super::actor_spell::cast_condition_gate(runtime, actor, session, state, spell, now)
    {
        super::operator_event(&format!(
            "event=rune_use_condition_gated gate={}",
            gate.key()
        ));
        return Some(UseDisposition::RequirementNotMet);
    }
    (spell.aggressive
        && state
            .cooldowns
            .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
            .is_some_and(|until| now < until))
    .then_some(UseDisposition::Exhausted)
}

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        committed: None,
        earned: EarnedNotice::NoneEarned,
        reward_granted: None,
        gate_message_id: None,
        potion_utterance: None,
        refusal_detail: None,
    }
}

#[derive(Debug)]
struct RuneTargetRefusal {
    disposition: UseDisposition,
    detail: Option<RefusalDetail>,
}

impl From<UseDisposition> for RuneTargetRefusal {
    fn from(disposition: UseDisposition) -> Self {
        Self {
            disposition,
            detail: None,
        }
    }
}

fn target(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    spell: &SpellDefinition,
    original: UseIntent,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    frame: super::wire_position::WirePositionFrame,
    visible_actor: impl Fn(ExactActorRef) -> bool,
) -> Result<(SpellTarget, LegacyRuneUse), RuneTargetRefusal> {
    // docs/reference/spells/utility-runes-2026-10-29.md:10: a creature
    // target must not turn into the movable item underneath that creature.
    if original.use_with.is_some()
        && matches!(
            spell.carrier,
            crate::spell::Carrier::Rune { item, .. } if item == RUNES.chameleon
        )
    {
        return Err(UseDisposition::TargetIllegal.into());
    }
    // Preserve `original` for retained payment/replay binding. Only the
    // decoded positional target enters the current physical frame once.
    let position = match original.use_with_position {
        Some(position) => {
            let physical = frame
                .unproject(oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                })
                .ok_or(UseDisposition::TargetIllegal)?;
            Some(SpellTargetPosition {
                x: physical.x,
                y: physical.y,
                floor: physical.floor,
            })
        }
        None => None,
    };
    let caster = runtime
        .read_actor_position(actor)
        .map_err(|_| UseDisposition::Rejected)?;
    if let Some((wire, physical)) = original.use_with_position.zip(position)
        && physical.floor != caster.position().floor
    {
        // Global wire z increases downwards. Use it for both frames before choosing the detail.
        let detail = frame.project(caster.position()).and_then(|actor| {
            RefusalDetail::of_floors(-i32::from(actor.floor), -i32::from(wire.floor))
        });
        return Err(RuneTargetRefusal {
            disposition: UseDisposition::TargetIllegal,
            detail,
        });
    }
    // Crystal 201189f8 Actions::useItemEx checks reach before resolving its target.
    let damage_to_player = selects_player_for_damage(spell);
    if damage_to_player
        && original.use_with.is_none()
        && let (Some(target), Some(profile)) = (position, spell.authored.as_ref())
    {
        use oteryn_gameplay_spell_rules::dispatch_plans::cast_legality::{
            PositionRefusal, reach_refusal,
        };
        let from = caster.position();
        match reach_refusal(
            profile,
            (from.x, from.y, from.floor),
            (target.x, target.y, target.floor),
        ) {
            Some(PositionRefusal::Range) => return Err(UseDisposition::TooFar.into()),
            Some(PositionRefusal::Spatial) => return Err(UseDisposition::TargetIllegal.into()),
            None => (),
        }
    }
    // Every target below is the caster or stands in its view.
    let entities = runtime.visible_entities_near(caster.position(), RUNE_VIEW_REACH);
    let census = runtime
        .positioned_actors_near(caster.position(), RUNE_VIEW_REACH)
        .map_err(|_| UseDisposition::Rejected)?;
    let intense_healing = matches!(
        spell.carrier,
        crate::spell::Carrier::Rune { item, .. } if item == RUNES.intense_healing
    );
    let heals_player = player_support_rune(spell);
    let entity = |a: ExactActorRef| {
        entities
            .creatures
            .iter()
            .find(|c| c.actor == a)
            .map(|c| EntityRef {
                identity: a.placement_identity(),
                generation: c.generation,
            })
            .or_else(|| {
                (matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item, .. } if item == RUNES.paralyze
                ) || heals_player
                    || (intense_healing && a == actor)
                    || (damage_to_player && a != actor))
                    .then(|| entities.players.iter().find(|p| p.actor == a))
                    .flatten()
                    .map(|p| EntityRef {
                        identity: a.placement_identity(),
                        generation: p.generation,
                    })
            })
    };
    let creature = if let Some(wanted) = original.use_with {
        let found = census.iter().find(|(a, p, _)| {
            a.placement_identity() == wanted.identity
                && entity(*a) == Some(wanted)
                && super::attack::sees(caster.position(), p.position())
        });
        Some(
            entity(found.ok_or(UseDisposition::TargetIllegal)?.0)
                .ok_or(UseDisposition::TargetIllegal)?,
        )
    } else if damage_to_player || (heals_player && position.is_some()) {
        let selected = if let Some(p) = position {
            let at = MovementLocalPosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            };
            if !super::attack::sees(caster.position(), at) {
                return Err(UseDisposition::NoTarget.into());
            }
            runtime
                .current_bottom_actor_on_cell_matching(at, |a| {
                    visible_actor(a)
                        && (a == actor
                            || entity(a).is_some()
                            || entities.npcs.iter().any(|npc| npc.actor == a))
                })
                .map_err(|_| UseDisposition::Rejected)?
        } else {
            Some(actor)
        };
        selected.map(|a| EntityRef {
            identity: a.placement_identity(),
            generation: a.actor_local_generation(),
        })
    } else if spell.needs_target
        && let Some(p) = position
    {
        // Native ordinary casts select the lowest actor id on a tile. Select it before
        // legality filtering and retain its exact generation; never fall through to a sibling.
        census
            .iter()
            .filter(|(a, at, _)| {
                let at = at.position();
                (at.x, at.y, at.floor) == (p.x, p.y, p.floor)
                    && entity(*a).is_some()
                    && super::attack::sees(caster.position(), at)
            })
            .min_by_key(|(a, _, _)| a.actor_local_id())
            .and_then(|(a, _, _)| entity(*a))
    } else {
        None
    };
    if heals_player
        && let Some(selected) = creature
        && !entities.players.iter().any(|player| {
            player.actor.placement_identity() == selected.identity
                && player.generation == selected.generation
        })
    {
        return Err(UseDisposition::TargetIllegal.into());
    }
    if (intense_healing || heals_player) && creature.is_none() {
        return Err(UseDisposition::NoTarget.into());
    }
    let mapped = if spell.needs_target && creature.is_some() {
        SpellTarget::AttackTarget
    } else {
        let at = if let Some(creature) = creature {
            census
                .iter()
                .find(|(a, _, _)| {
                    a.placement_identity() == creature.identity && entity(*a) == Some(creature)
                })
                .map(|(_, at, _)| at.position())
                .ok_or(UseDisposition::TargetIllegal)?
        } else {
            caster.position()
        };
        let physical_position = position.unwrap_or(SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        });
        if spell.needs_target
            && position.is_some()
            && !super::actor_spell::native_combat_cast::direct_companion_spell(spell)
        {
            return Err(UseDisposition::NoTarget.into());
        }
        SpellTarget::Position(physical_position)
    };
    Ok((
        mapped,
        LegacyRuneUse {
            original,
            creature,
            fence,
        },
    ))
}

pub(super) fn spell_disposition(disposition: SpellCastDisposition) -> UseDisposition {
    match disposition {
        SpellCastDisposition::Cast => UseDisposition::Committed,
        SpellCastDisposition::CoolingDown => UseDisposition::Exhausted,
        SpellCastDisposition::LevelTooLow
        | SpellCastDisposition::MagicLevelTooLow
        | SpellCastDisposition::NotEnoughMana
        | SpellCastDisposition::NotEnoughSoul
        | SpellCastDisposition::NotAvailable => UseDisposition::RequirementNotMet,
        SpellCastDisposition::TargetRequired => UseDisposition::NoTarget,
        SpellCastDisposition::TargetIllegal => UseDisposition::TargetIllegal,
        SpellCastDisposition::Rejected => UseDisposition::Rejected,
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Source targets retain their wire coordinates for replay and enter the
    /// physical frame in [`target`]. Other Bundles retain legacy receipt binding.
    fn with_runtime_floor(&self, mut intent: UseIntent) -> UseIntent {
        if !self
            .effective_rooms()
            .gate_wire_position()
            .is_some_and(|room| room.pinned_activity_source_room().is_some())
            && let Some(position) = &mut intent.use_with_position
        {
            position.floor = self.runtime_floor(position.floor);
        }
        intent
    }

    /// The number of a rune spell on the wire.
    fn rune_index(&self, spell: &SpellDefinition) -> Option<NonZeroU32> {
        self.spells
            .spells
            .iter()
            .position(|s| s.key == spell.key)
            .and_then(|i| u32::try_from(i).ok()?.checked_add(1))
            .and_then(NonZeroU32::new)
    }

    fn rune_target(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        intent: UseIntent,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<(SpellTarget, LegacyRuneUse), RuneTargetRefusal> {
        let frame = self
            .wire_position_frame(runtime)
            .ok_or(UseDisposition::Rejected)?;
        let now = self.owner_now();
        let staff_access = self.states.staff_world.group(actor) >= 4;
        target(runtime, actor, spell, intent, fence, frame, |target| {
            !states.player_hidden_from(runtime, actor, target, now)
                && (target == actor
                    || staff_access
                    || (!runtime
                        .actor_staff_visibility(target)
                        .is_ok_and(|flags| flags.0)
                        && states.native_actor_invisible(runtime, target, None, now) != Some(true)))
        })
    }

    pub(in crate::gameplay_transport) fn reprove_player_rune_tile(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &super::actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        spell: &SpellDefinition,
        legacy: &LegacyRuneUse,
    ) -> Result<(), UseDisposition> {
        if legacy.original.use_with.is_none()
            && legacy.original.use_with_position.is_some()
            && (selects_player_for_damage(spell) || player_support_rune(spell))
        {
            if !states.current_cooldown_transport(
                actor,
                legacy.fence.game_session_id,
                legacy.fence.connection_generation.get(),
            ) {
                return Err(UseDisposition::Rejected);
            }
            let (_, current) = self
                .rune_target(
                    runtime,
                    states,
                    actor,
                    spell,
                    legacy.original.clone(),
                    legacy.fence,
                )
                .map_err(|refusal| refusal.disposition)?;
            if current.creature != legacy.creature {
                return Err(UseDisposition::TargetIllegal);
            }
        }
        Ok(())
    }

    pub(super) async fn use_legacy_rune(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        key: Option<ItemKey>,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        let command_id = command.command_id;
        // The wire answer names no reason, so the log does.
        let refused = move |reason: &'static str| {
            super::command_refused(command_id, reason);
            Some(UseOutcome::rejected())
        };
        let intent = self.with_runtime_floor(intent);
        let sessions =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone());
        let Some((current, _)) = read_while_busy(self.root, Some, async || {
            sessions.current_session_at(command.game_session_id).await
        })
        .await
        else {
            return refused("rune_session_unread");
        };
        if current.session_state() != crate::foundation::GameSessionState::Active
            || super::item_fence_of(current) != command.item_fence
            || command.item_fence.is_none()
        {
            return refused("rune_session_moved");
        }
        match self.replay_legacy_rune(actor, command, &intent).await {
            NativeCastDispatch::Outcome(cast) => {
                if cast.disposition == SpellCastDisposition::Rejected {
                    return refused("rune_replay");
                }
                return Some(outcome(spell_disposition(cast.disposition)));
            }
            NativeCastDispatch::RuneRefused(reason) => return Some(outcome(reason)),
            NativeCastDispatch::Pending => return None,
            NativeCastDispatch::NotApplicable => (),
        }
        // A retained original is resolved before current handles, custody or target reads.
        let retained = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_native
                .iter()
                .find(|p| p.is_for(actor, command.game_session_id))
                .map(|p| (p.command.command_id().get(), p.intent.clone()))
        };
        let (rune, legacy) = if let Some((id, (_, rune, _, legacy))) = retained {
            let (Some(rune), Some(legacy)) = (rune, legacy) else {
                return None;
            };
            if id != command.command_id || legacy.original != intent {
                return None;
            }
            (rune, legacy)
        } else {
            let Some(fence) = command.item_fence else {
                return refused("rune_item_fence");
            };
            let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
                return refused("rune_content");
            };
            let plain_use = is_plain(&intent);
            let (instance, entry) = if plain_use {
                let Some(ItemKey::Instance(instance)) = key else {
                    return Some(outcome(UseDisposition::StaleState));
                };
                let backpack = read_while_busy(self.root, backpack_failure, async || {
                    self.root
                        .read_character_backpack(self.character, fence.character_id)
                        .await
                })
                .await;
                let Some(Some(backpack)) = backpack else {
                    return refused("rune_backpack_unread");
                };
                let entry = backpack
                    .entries
                    .iter()
                    .find(|entry| entry.item.item_instance_id == instance);
                (instance, entry.map(|entry| entry.item.definition.clone()))
            } else {
                let inventory = read_while_busy(self.root, inventory_failure, async || {
                    self.root
                        .read_item_use_inventory(self.character, self.holder, fence)
                        .await
                })
                .await;
                let Some(inventory) = inventory else {
                    return refused("rune_inventory_unread");
                };
                let instance = match (&intent.target, key) {
                    (UseTarget::Item(_), Some(ItemKey::Instance(instance))) => instance,
                    (UseTarget::ItemByDefinition(reference), None) => {
                        let runtime = self.runtime.lock().await;
                        let Some((key, revision)) = super::item_ref_admission::pinned_index(
                            &runtime,
                            self.active_generation,
                        )
                        .and_then(|index| index.definition_at(*reference)) else {
                            return Some(outcome(UseDisposition::StaleState));
                        };
                        let definition = crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        };
                        let states = self.states.spell_states.lock().await;
                        let reserved = states
                            .item_uses
                            .reserved_sources(actor, command.game_session_id);
                        let Ok(instance) = inventory.first_unreserved(&definition, reserved) else {
                            return Some(outcome(UseDisposition::NothingToUse));
                        };
                        instance
                    }
                    _ => return Some(outcome(UseDisposition::StaleState)),
                };
                if !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, Some(instance))
                {
                    return refused("rune_player_trade");
                }
                let entry = inventory
                    .backpack
                    .iter()
                    .flat_map(|bag| &bag.entries)
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .map(|entry| &entry.item)
                    .chain(&inventory.equipment)
                    .find(|item| item.item_instance_id == instance);
                (instance, entry.map(|item| item.definition.clone()))
            };
            // The original instance can still be named by the connection when its coin stack
            // has already been consumed. Check the receipt before refusing the absent entry.
            if plain_use
                && entry.is_none()
                && let Some(outcome) = self
                    .use_coin(actor, command, ItemKey::Instance(instance), true)
                    .await
            {
                return outcome;
            }
            let Some(entry) = entry else {
                return Some(outcome(UseDisposition::StaleState));
            };
            let Some(spell) = rune_of(self.spells, native, &entry, plain_use) else {
                if plain_use {
                    // The rune offer extends USE. A plain non-rune use still
                    // reaches the ordinary fenced item owners.
                    let outcome = tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        self.use_item_completion(actor, command, ItemKey::Instance(instance)),
                    )
                    .await
                    .ok()
                    .flatten()?;
                    if self.item_use_pending(actor, command.game_session_id).await {
                        return None;
                    }
                    return Some(outcome);
                }
                return Some(outcome(UseDisposition::NothingToUse));
            };
            if !field_runes && needs_field_runes(spell) {
                return refused("rune_field_capability");
            }
            let index = self.rune_index(spell)?;
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(state) = states.get(&runtime, actor, command.game_session_id) else {
                return refused("rune_caster_state");
            };
            if super::item_ref_admission::pinned_index(&runtime, self.active_generation).is_none() {
                return refused("rune_item_index");
            }
            if let Some(refused) = caster_refusal(
                &runtime,
                actor,
                command.game_session_id,
                state,
                spell,
                self.owner_now(),
            ) {
                return Some(outcome(refused));
            }
            if !visible {
                return Some(outcome(UseDisposition::TargetIllegal));
            }
            let (mapped, legacy) =
                match self.rune_target(&runtime, &states, actor, spell, intent, fence) {
                    Ok(value) => value,
                    Err(refusal) => {
                        if refusal.disposition == UseDisposition::Rejected {
                            return refused("rune_target_unread");
                        }
                        return Some(UseOutcome {
                            refusal_detail: refusal.detail,
                            ..outcome(refusal.disposition)
                        });
                    }
                };
            (
                ItemSpellCastIntent {
                    intent: SpellCastIntent {
                        spell: index,
                        target: mapped,
                        aim_at_target: false,
                    },
                    rune_item_instance: instance,
                    expected_state_revision: 0,
                    target_item: None,
                },
                legacy,
            )
        };
        if !self.ensure_source_map_initialized().await {
            let native = self.active_generation.and_then(|a| a.native_gameplay())?;
            let id = crate::foundation::CommandId::new(command.command_id).ok()?;
            let reference = crate::foundation::CommandRef::new(command.game_session_id, id);
            return match self
                .refuse_unstarted_native_cast("rune_source_map", actor, reference, native)
                .await
            {
                NativeCastDispatch::Outcome(cast) => {
                    // The proof above shows that nothing was issued, so the command may repeat.
                    if let Some(busy) = crate::durability::checkout_refusal_ended_attempt(true) {
                        super::flag_busy(busy);
                    }
                    Some(outcome(spell_disposition(cast.disposition)))
                }
                _ => None,
            };
        }
        // Like a spoken cast, the rune waits for a busy holder before its access is decided.
        let access_budget = super::AdmissionRetryBudget::for_command(self.root);
        let access = self
            .refresh_and_apply_spell_access_with_budget(
                actor,
                command.game_session_id,
                Some(&access_budget),
            )
            .await;
        drop(access_budget);
        match self
            .cast_rune_item(
                actor,
                command.game_session_id,
                command.command_id,
                &rune,
                legacy,
                &access,
            )
            .await
        {
            NativeCastDispatch::Pending => None,
            NativeCastDispatch::RuneRefused(disposition) => Some(outcome(disposition)),
            NativeCastDispatch::NotApplicable => Some(outcome(UseDisposition::NothingToUse)),
            NativeCastDispatch::Outcome(cast) => {
                if cast.disposition == SpellCastDisposition::Cast {
                    self.states.note_rune_cast(command.game_session_id);
                }
                let disposition = spell_disposition(cast.disposition);
                Some(outcome(disposition))
            }
        }
    }
}
